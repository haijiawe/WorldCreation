/**
 * 世界状态视图的容器（`world_state_view`，四层：地理 / 经济 / 生态 / 文明）。
 *
 * ## 一次只读一层，而且读过的层不重复读
 *
 * 命令带 `layer` 参数，一次只回一层。四个 body 形状完全不同，屏幕上又只能显示一层，
 * 所以这里只请求当前页签的那一层；切回来时直接用缓存，不再发请求。
 *
 * 与 `views/LayerViewPanel.tsx` 的两点差别：
 *
 * 1. 这里**允许**缓存：那一族每次回答都带自己的 `coverage` 判定，缓存旧回答会让玩家
 *    同时看到两个 tick 的覆盖结论；这一族读的是当前状态快照，没有覆盖判定，同一层
 *    在本次挂载内重复请求只是浪费一次 IPC。失败也会按层缓存，切回来仍能看到原因并重试。
 * 2. 四个子面板由并行同事实现，所以渲染器通过 props 注入；没注入时用内置的最小兜底
 *    （把顶层标量列成 `<dl>`，数组只报条数），保证本容器自己能跑、能测。
 *
 * 晚到的响应一律丢弃：`tokenRef` 是递增的，响应回来时只要不是最新一轮就直接忽略，
 * 否则「先点地理、马上点经济」会把地理的 body 画在经济页签下。
 *
 * ## 自动刷新（JOB-0122）：定时检查版本戳，不是推流
 *
 * 这个仓库没有推流通道（没有 websocket，宿主也不会主动推），所以「世界在跑时画面会自己
 * 变」只能靠**代价可控的轮询**，而且必须诚实说明它不是服务端推送：
 *
 * 1. 每隔 {@link STAMP_POLL_INTERVAL_MS} 毫秒读一次**版本戳**——一条 `world_overview`
 *    单行投影（几十字节），不是整层数据。版本戳没变就什么都不做，这是这条缺口的关键：
 *    「世界变没变」的代价必须远小于「重拉一层」。
 * 2. 只有当版本戳变了，才静默重拉当前页签的那一层：**不切 loading 态**，旧数据留在屏幕上
 *    直到新数据落地，避免每次检查都闪一下空白。
 * 3. 世界没在跑（`running=false`）、没选世界、页面隐藏（`document.hidden`）、或这条传输
 *    没有版本戳读口时，一律不轮询。关掉开关也同样不读。
 *
 * 检查失败只更新那行小字并保留现有数据：一次定时检查失败不该把已经画出来的世界擦掉。
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import {
  ErrorCode,
  type CivilizationView,
  type EcologyView,
  type EconomyView,
  type GeographyView,
  type MaterialView,
} from '@worldcreation/contracts';

import {
  STATE_LAYER_LABELS,
  STATE_LAYERS,
  formatQuantity,
  type StateLayer,
  type StateViewAnswer,
  type StateViewClient,
} from './client';
import { explainStateViewError, type StateViewFailure } from './errors';
import { FailureCard, type FailureCardFacts } from '../pages/panelStates';
import './state.css';

/** 每层渲染器的注入点；缺省项走内置兜底。 */
export interface StateViewRenderers {
  geography: (view: GeographyView) => ReactNode;
  economy: (view: EconomyView) => ReactNode;
  ecology: (view: EcologyView) => ReactNode;
  civilization: (view: CivilizationView) => ReactNode;
  material: (view: MaterialView) => ReactNode;
}

export interface StateViewPanelProps {
  readonly client: StateViewClient;
  /** 选中的世界；为 null 时不发请求。 */
  readonly worldId: string | null;
  /** 挂载时先读哪一层，默认 geography。 */
  readonly initialLayer?: StateLayer;
  /** 正式子面板接进来之前可以只传其中几项。 */
  readonly renderers?: Partial<StateViewRenderers>;
  /**
   * 世界是否正在推进。默认 true：今天宿主没有后台 runner，世界只靠 `advance_world`
   * 离散推进，所以「有世界可看」就算在跑。将来真有了后台推进，由页面在暂停时传 false，
   * 轮询随之停下——那时这条缺口才算完全补上。
   */
  readonly running?: boolean;
}

/**
 * 版本戳的检查间隔（毫秒）。
 *
 * 为什么是 3 秒：一次检查只读一条 `world_overview` 单行投影，代价是「一行」而不是
 * 「一层」，所以间隔的取舍只在体验上。1 秒会让世界一直在跑时每秒一次 IPC，风扇和日志都
 * 不值；5 秒以上，玩家点完推进后要盯着旧数字等好几秒。2–5 秒这条带子里，3 秒是「看起来
 * 是活的」与「不值得关掉」之间的中点。
 */
export const STAMP_POLL_INTERVAL_MS = 3_000;

type CachedEntry =
  | { readonly status: 'ready'; readonly answer: StateViewAnswer }
  | { readonly status: 'error'; readonly failure: StateViewFailure };

type PanelPhase =
  | { readonly status: 'no-world' }
  | { readonly status: 'loading'; readonly layer: StateLayer }
  | { readonly status: 'ready'; readonly layer: StateLayer; readonly answer: StateViewAnswer }
  | { readonly status: 'error'; readonly layer: StateLayer; readonly failure: StateViewFailure };

export function StateViewPanel({
  client,
  worldId,
  initialLayer = 'geography',
  renderers,
  running = true,
}: StateViewPanelProps) {
  const [layer, setLayer] = useState<StateLayer>(initialLayer);
  const [reloadNonce, setReloadNonce] = useState(0);
  const [phase, setPhase] = useState<PanelPhase>(
    worldId === null ? { status: 'no-world' } : { status: 'loading', layer: initialLayer },
  );
  // 自动刷新默认开：这条缺口的全部意义就是「世界在跑时数字会自己变」，默认关等于没修。
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [pollNote, setPollNote] = useState<PollNote>({ status: 'idle' });
  // 页面可见性是这行小字要说的事实之一，所以进 state；轮询本身另直接读 document.hidden。
  const [pageHidden, setPageHidden] = useState(
    () => typeof document !== 'undefined' && document.hidden === true,
  );

  // 本次挂载内的按层缓存（含失败）。worldId 一换就整张作废：另一层的读数是另一个世界的。
  const cacheRef = useRef(new Map<StateLayer, CachedEntry>());
  const worldRef = useRef<string | null>(worldId);
  // 单调递增的响应令牌：只有最新一轮的响应可以落地。
  const tokenRef = useRef(0);
  // 手上这份数据对应的世界 revision；null = 还不知道（没有数据或上次读失败）。
  const revisionRef = useRef<string | null>(null);
  // 上一次检查还没回来时不再发第二次：网络慢时不该把检查排成队伍。
  const inFlightRef = useRef(false);
  // 检查回调要读「此刻正在看哪一层」，但不该因为切层就把定时器重建一遍。
  const layerRef = useRef(layer);
  const stampReader = client.stamp;

  useEffect(() => {
    layerRef.current = layer;
    if (worldId === null) {
      tokenRef.current += 1;
      cacheRef.current.clear();
      worldRef.current = null;
      revisionRef.current = null;
      setPhase({ status: 'no-world' });
      return undefined;
    }
    if (worldRef.current !== worldId) {
      worldRef.current = worldId;
      tokenRef.current += 1;
      cacheRef.current.clear();
      revisionRef.current = null;
    }

    const cached = cacheRef.current.get(layer);
    if (cached !== undefined) {
      // 这一层已经读过：切回来不再请求，也把还在路上的旧响应作废。
      tokenRef.current += 1;
      revisionRef.current = cached.status === 'ready' ? cached.answer.revision : null;
      setPhase(cachedEntryToPhase(layer, cached));
      return undefined;
    }

    const token = (tokenRef.current += 1);
    setPhase({ status: 'loading', layer });
    void (async () => {
      try {
        const answer = await client.view(layer, { worldId });
        if (tokenRef.current !== token) {
          return;
        }
        cacheRef.current.set(layer, { status: 'ready', answer });
        // 记下这份数据对应的版本：之后每次检查拿它和世界的当前版本比。
        revisionRef.current = answer.revision;
        setPhase({ status: 'ready', layer, answer });
      } catch (error) {
        if (tokenRef.current !== token) {
          return;
        }
        const failure = explainStateViewError(error);
        cacheRef.current.set(layer, { status: 'error', failure });
        revisionRef.current = null;
        setPhase({ status: 'error', layer, failure });
      }
    })();
    return () => {
      tokenRef.current += 1;
    };
  }, [client, worldId, layer, reloadNonce]);

  // 页面可见性：既用来暂停检查，也用来让那行小字说真话。
  useEffect(() => {
    if (typeof document === 'undefined') {
      return undefined;
    }
    const onVisibilityChange = () => {
      setPageHidden(document.hidden === true);
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, []);

  /**
   * 定时检查版本戳（JOB-0122）。
   *
   * 这是「世界在跑时数字自己变」的全部机制——没有推流通道，就只有这条定时器。它每
   * {@link STAMP_POLL_INTERVAL_MS} 毫秒读一次单行版本戳，只有变了才重拉当前层，而且
   * 重拉走的是「静默」路径：不切 loading，旧数据一直留到新数据落地。
   */
  useEffect(() => {
    if (!autoRefresh || !running || worldId === null || stampReader === undefined) {
      setPollNote({ status: 'idle' });
      return undefined;
    }
    let cancelled = false;
    const check = async () => {
      // 页面隐藏时跳过这一拍：看不见的页面没有理由花 IPC，切回来下一拍自然补上。
      if (cancelled || document.hidden === true || inFlightRef.current) {
        return;
      }
      inFlightRef.current = true;
      try {
        const stamp = await stampReader(worldId);
        if (cancelled) {
          return;
        }
        const known = revisionRef.current;
        if (known === null || stamp.revision === known) {
          // 没有旧数据可比时只把版本戳记成基线：此时重拉没有「更新」可言，
          // 而首屏请求本来就已经在路上了。
          revisionRef.current = stamp.revision;
          setPollNote({ status: 'unchanged', revision: stamp.revision });
          return;
        }
        const target = layerRef.current;
        const token = (tokenRef.current += 1);
        const answer = await client.view(target, { worldId });
        if (cancelled || tokenRef.current !== token || layerRef.current !== target) {
          // 期间切了层或换了世界：这轮数据不再属于屏幕上那一页。
          return;
        }
        cacheRef.current.set(target, { status: 'ready', answer });
        revisionRef.current = answer.revision;
        setPhase({ status: 'ready', layer: target, answer });
        setPollNote({ status: 'refreshed', revision: answer.revision });
      } catch {
        if (cancelled) {
          return;
        }
        // 检查失败不清屏：已经画出来的世界继续留着，只让那行小字说明刚刚没读成。
        setPollNote({ status: 'failed' });
      } finally {
        inFlightRef.current = false;
      }
    };
    const timer = window.setInterval(() => {
      void check();
    }, STAMP_POLL_INTERVAL_MS);
    return () => {
      cancelled = true;
      inFlightRef.current = false;
      window.clearInterval(timer);
    };
  }, [autoRefresh, running, worldId, client, stampReader]);

  /** 「重试」：只作废当前层的缓存，其它层不受影响。 */
  const reload = useCallback(() => {
    cacheRef.current.delete(layer);
    setReloadNonce((value) => value + 1);
  }, [layer]);

  const select = useCallback((next: StateLayer) => {
    setLayer(next);
  }, []);

  // worldId 刚从 null 变成有值时，effect 还没跑：这一帧不能什么都不画。
  const shown: PanelPhase =
    phase.status === 'no-world' && worldId !== null
      ? { status: 'loading', layer }
      : phase;

  return (
    <section className="state-panel" data-testid="state-view-panel">
      <h2 className="state-panel__title">世界状态视图</h2>
      <p className="state-panel__note">
        command <code>world_state_view</code> · 读的是当前状态快照（不是事实日志），
        所以没有覆盖判定；一次只读当前页签的那一层。
      </p>
      {/* 开关与代价说明放在世界选择之前：它们描述的是这个面板的行为，不是某个世界的数据。 */}
      <div className="state-panel__refresh" data-testid="state-view-refresh">
        <label className="state-panel__refresh-toggle">
          <input
            type="checkbox"
            data-testid="state-view-auto-refresh"
            checked={autoRefresh}
            onChange={(event) => {
              setAutoRefresh(event.currentTarget.checked);
              setPollNote({ status: 'idle' });
            }}
          />
          <span>自动刷新（{autoRefresh ? '开' : '关'}）</span>
        </label>
        <span className="state-panel__refresh-state" data-testid="state-view-refresh-state">
          {refreshStateText({
            automatic: autoRefresh,
            hasStampReader: stampReader !== undefined,
            worldId,
            running,
            hidden: pageHidden,
            note: pollNote,
          })}
        </span>
        <p className="state-panel__refresh-note" data-testid="state-view-refresh-note">
          这是定时检查，不是服务端推送：每隔 {STAMP_POLL_INTERVAL_MS / 1000} 秒读一次世界
          版本戳（revision），变了才重拉当前层；世界没在跑或页面隐藏时暂停，检查失败保留当前
          数据。
        </p>
      </div>
      {worldId === null ? (
        <p className="state-panel__empty" data-testid="state-view-no-world">
          先选一个世界：没有选中世界时不发请求（宿主会把空 world_id 当成参数错误拒掉，
          也不会回落到「当前世界」）。
        </p>
      ) : (
        <>
          <div
            className="state-panel__tabs"
            role="tablist"
            aria-label="世界状态分层"
            data-testid="state-view-tabs"
          >
            {STATE_LAYERS.map((name) => {
              const active = name === layer;
              return (
                <button
                  key={name}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  className={
                    active ? 'state-panel__tab state-panel__tab--active' : 'state-panel__tab'
                  }
                  data-testid={`state-tab-${name}`}
                  onClick={() => select(name)}
                >
                  {STATE_LAYER_LABELS[name]}
                </button>
              );
            })}
          </div>
          {shown.status === 'loading' ? (
            <div
              className="state-panel__status state-panel__status--loading"
              role="status"
              data-testid="state-view-loading"
            >
              正在读取「{STATE_LAYER_LABELS[shown.layer]}」层…
            </div>
          ) : null}
          {shown.status === 'error' ? (
            /* 错误态走共享的 FailureCard，而不是本组件自己再拼一张卡：同一个失败在
             * 状态视图里长成另一副样子，读者会以为是两种毛病。
             * test-id 由 `panel` 拼出来，传 state-view 就得到 state-view-error /
             * -title / -code / -reason / -explanation / -recovery / state-view-retry，
             * 与合并前逐字一致。 */
            <FailureCard
              panel="state-view"
              failure={toFailureCardFacts(shown.failure)}
              alwaysOfferRetry
              onReload={reload}
            />
          ) : null}
          {shown.status === 'ready' ? (
            <div className="state-panel__body" data-testid="state-view-body">
              <p className="state-panel__meta" data-testid="state-view-meta">
                层 <code>{shown.answer.layer}</code> · tick{' '}
                <span className="state-panel__num">{shown.answer.tick}</span> · 世界{' '}
                <code>{shown.answer.worldId}</code>
              </p>
              {renderBody(shown.layer, shown.answer.view, renderers)}
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}

/** 最近一次定时检查的结果；只驱动那行小字，不参与任何渲染判定。 */
type PollNote =
  | { readonly status: 'idle' }
  | { readonly status: 'unchanged'; readonly revision: string }
  | { readonly status: 'refreshed'; readonly revision: string }
  | { readonly status: 'failed' };

/**
 * 自动刷新当前状态的一句话说明。
 *
 * 「为什么现在没在检查」有好几种原因，玩家分不清「关了」「没选世界」「世界停了」
 * 「页面被切走了」，所以这里逐条说清楚，而不是只写一个「开/关」。
 */
function refreshStateText(input: {
  readonly automatic: boolean;
  readonly hasStampReader: boolean;
  readonly worldId: string | null;
  readonly running: boolean;
  readonly hidden: boolean;
  readonly note: PollNote;
}): string {
  const every = `每 ${STAMP_POLL_INTERVAL_MS / 1000} 秒`;
  if (!input.automatic) {
    return '已关闭：只在切层或手动刷新时读取';
  }
  if (!input.hasStampReader) {
    return '不可用：这条传输没有版本戳读口，不会轮询';
  }
  if (input.worldId === null) {
    return '已开启：选中世界后开始检查';
  }
  if (!input.running) {
    return '已开启：世界没在跑，暂停检查';
  }
  if (input.hidden) {
    return '已开启：页面已隐藏，暂停检查';
  }
  switch (input.note.status) {
    case 'unchanged':
      return `${every}检查一次：世界仍是第 ${input.note.revision} 版，不重拉`;
    case 'refreshed':
      return `${every}检查一次：世界已到第 ${input.note.revision} 版，已重拉当前层`;
    case 'failed':
      return `${every}检查一次：上一次检查失败，保留当前数据`;
    case 'idle':
      return `${every}检查一次：等下一次检查`;
  }
}

function cachedEntryToPhase(layer: StateLayer, entry: CachedEntry): PanelPhase {
  return entry.status === 'ready'
    ? { status: 'ready', layer, answer: entry.answer }
    : { status: 'error', layer, failure: entry.failure };
}

/**
 * 状态视图的失败事实 → 共享失败卡的事实。
 *
 * 语气只影响左边条颜色与是否给「刷新」：`BACKPRESSURE` 是负载保护而不是失败，
 * 其余按可重试与否由失败卡决定给不给按钮；本组件另外传 `alwaysOfferRetry`，
 * 因为按层重试的代价与首读相同。
 *
 * 没有稳定码时（传输层失败）显示占位文案，而不是留一个空白的 `code` 元素。
 */
function toFailureCardFacts(failure: StateViewFailure): FailureCardFacts {
  const kind: FailureCardFacts['kind'] =
    failure.code === ErrorCode.Backpressure
      ? 'backpressure'
      : failure.retryable
        ? 'retryable'
        : 'not_retryable';
  return {
    kind,
    code: failure.code ?? '（无稳定码）',
    title: failure.title,
    explanation: failure.explanation,
    recovery: failure.recovery,
    retryable: failure.retryable,
    reason: failure.reason,
  };
}

/**
 * 页签的 `layer` 是唯一判据（body 在线上是 untagged），所以分派必须按它来，而不是
 * 嗅探 body 里有哪些键。
 */
function renderBody(
  layer: StateLayer,
  view: StateViewAnswer['view'],
  renderers: Partial<StateViewRenderers> | undefined,
): ReactNode {
  switch (layer) {
    case 'geography': {
      const body = view as GeographyView;
      return renderers?.geography?.(body) ?? <FallbackBody layer={layer} view={body} />;
    }
    case 'economy': {
      const body = view as EconomyView;
      return renderers?.economy?.(body) ?? <FallbackBody layer={layer} view={body} />;
    }
    case 'ecology': {
      const body = view as EcologyView;
      return renderers?.ecology?.(body) ?? <FallbackBody layer={layer} view={body} />;
    }
    case 'civilization': {
      const body = view as CivilizationView;
      return renderers?.civilization?.(body) ?? <FallbackBody layer={layer} view={body} />;
    }
    case 'material': {
      const body = view as MaterialView;
      return renderers?.material?.(body) ?? <FallbackBody layer={layer} view={body} />;
    }
  }
}

/** 顶层字段的中文说明；未列出的键直接显示 wire 名，不猜意思。 */
const FIELD_LABELS: Readonly<Record<string, string>> = {
  regions: '区域',
  locations: '地点',
  grid_columns: '地图列数',
  grid_rows: '地图行数',
  total_food_capacity_g: '食物容量合计（克）',
  total_food_stock_g: '食物库存合计（克）',
  treasury: '国库',
  money_supply: '货币总量',
  purse_count: '钱包数',
  purses: '钱包',
  markets: '市场',
  total_grain_stock_g: '粮食库存合计（克）',
  total_meal_stock_g: '成品餐库存合计（克）',
  species_count: '物种数',
  species: '物种',
  total_biomass_g: '生物量合计（克）',
  biomass_by_trophic: '按营养级汇总',
  stage: '当前阶段',
  stage_since_tick: '进入本阶段的 tick',
  stage_ordinal: '阶段序号',
  discovered: '已解锁科技',
  next_tech: '下一项科技',
  population: '人口',
  parcels: '地块（按用途）',
  structures: '建筑（按作品）',
  fields: '田块（按作物）',
  herds: '畜群（按品种）',
  deposits: '矿脉（按货）',
  vehicles: '载具（按作品）',
  total_parcel_count: '地块数量合计',
  total_parcel_area_bp: '地块面积合计（基点）',
  total_structure_count: '建筑数量合计',
  total_built_structure_count: '已落成建筑合计',
  total_field_count: '田块数量合计',
  total_field_area_bp: '田块面积合计（基点）',
  total_herd_count: '畜群数量合计',
  total_head_count: '牲畜头数合计',
  total_deposit_count: '矿脉数量合计',
  total_deposit_remaining_g: '矿脉剩余可采量合计（克）',
  total_deposit_mined_g: '矿脉已采量合计（克）',
  total_vehicle_count: '载具数量合计',
  total_vehicle_load_g: '载具载重合计（克）',
};

interface FallbackBodyProps {
  readonly layer: StateLayer;
  readonly view: GeographyView | EconomyView | EcologyView | CivilizationView | MaterialView;
}

/**
 * 最小兜底：顶层标量逐行列出来，数组只报条数，并明确写出「还没有专门的视图」——
 * 不假装这是正式布局，也不把结构体摊平成误导性的数字。
 */
function FallbackBody({ layer, view }: FallbackBodyProps) {
  const entries = Object.entries(view as unknown as Record<string, unknown>);
  return (
    <div className="state-panel__fallback" data-testid="state-view-fallback">
      <p className="state-panel__hint" data-testid="state-view-fallback-note">
        这块还没有专门的视图（{STATE_LAYER_LABELS[layer]}层）：先按原始字段列出，数组只报条数。
        对应的面板接进来之后会替换成正式布局。
      </p>
      <dl className="state-panel__dl">
        {entries.map(([key, value]) => (
          <div className="state-panel__row" key={key} data-testid={`state-view-fallback-${key}`}>
            <dt className="state-panel__dt">
              <span>{FIELD_LABELS[key] ?? key}</span> <code className="state-panel__key">{key}</code>
            </dt>
            <dd className="state-panel__dd">{renderFallbackValue(value)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function renderFallbackValue(value: unknown): ReactNode {
  if (value === null || value === undefined) {
    return <span className="state-panel__muted">无</span>;
  }
  if (Array.isArray(value)) {
    return <span className="state-panel__num">{value.length} 条</span>;
  }
  if (typeof value === 'boolean') {
    return <span>{value ? '是' : '否'}</span>;
  }
  if (typeof value === 'number' || typeof value === 'bigint') {
    return <span className="state-panel__num">{formatQuantity(value)}</span>;
  }
  if (typeof value === 'object') {
    return <span className="state-panel__muted">结构体</span>;
  }
  return <code>{String(value)}</code>;
}
