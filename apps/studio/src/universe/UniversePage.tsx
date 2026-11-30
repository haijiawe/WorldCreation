/**
 * Studio "星图" page (JOB-0006 §4.3.3): a read-only view of one universe.
 *
 * 它显示什么，以及为什么：
 *
 * - 一个 seed 字段。universe 是 seed 的纯函数（§4.3），所以 seed
 *   *就是*查询键：改它就会从第一页重新开始。该字段在
 *   离开页面之前就被校验——“0”、首尾空白、前导
 *   `+` 与非十进制内容都会被可见消息拒绝，而不是被
 *   悄悄规范化，因为 §4.3 让其中每一种都是 `INVALID_ARGUMENT`。
 * - 星系视图（`GalaxyView`）：把这一页的系统画成可缩放、可平移的星图，而不是
 *   一串列表。每个系统一个节点，行星画在轨道环上；点选或键盘选中后出现侧栏
 *   摘要。坐标是**派生**的展示布局，不是世界坐标（DTO 里没有坐标字段），
 *   界面必须写明这一点；画不出位置的系统进“未定位”列表，而不是堆在原点。
 * - `truncated_planets > 0` 会作为独立的警告行显示。当前后端
 *   从不截断（它改为拒绝过大的页），所以这条提示的存在
 *   是为了万一那点变了，字段仍保持诚实。
 *
 * 它有意**不做**的事：没有“跳到这颗行星”的控件，
 * 也不取行星详情。§4.3.2 让 `detail`（整个 `WorldOutput`）不进
 * 这个视图；打开一颗行星归后续切片。
 *
 * 页面渲染 `docs/07-studio-ui-and-projection.md` §3 的五种状态，
 * through the shared `PanelStatus`, so empty ("这个种子没有系统") is never shown as
 * 因此空（“这个种子没有系统”）绝不显示为失败，且 `BACKPRESSURE` 保留自己的卡片。
 */
import { type FormEvent, useState } from 'react';

import { PanelStatus } from '../pages/panelStates';
import { GalaxyView } from './GalaxyView';
import {
  canLoadMore,
  useUniverseMap,
  visibleSystems,
  type UniverseMapState,
} from './useUniverseMap';
import {
  UNIVERSE_MAP_DEFAULT_LIMIT,
  UNIVERSE_MAP_MAX_LIMIT,
  type UniverseMapClient,
} from './client';
import './universe.css';

/** 种子必须以十进制书写，并且不能为 0（§4.3.1）。 */
const SEED_PATTERN = /^[1-9]\d*$/;

export interface UniversePageProps {
  readonly client: UniverseMapClient;
  /** * 挂载时显示并查询的 seed。 */
  readonly initialSeed?: string;
  /** * 每页的系统数；契约把它上限定为 64，client 超出就拒绝。 */
  readonly pageLimit?: number;
}

export function UniversePage({
  client,
  initialSeed = '1',
  pageLimit = UNIVERSE_MAP_DEFAULT_LIMIT,
}: UniversePageProps) {
  const [draftSeed, setDraftSeed] = useState(initialSeed);
  const [committedSeed, setCommittedSeed] = useState(initialSeed);
  const [fieldError, setFieldError] = useState<string | null>(null);

  const { state, reload, loadMore } = useUniverseMap({ client, seed: committedSeed, pageLimit });

  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    // 不做裁剪：§4.3 把首尾空白当作畸形 seed，而一个
    // 悄悄剥掉它的 UI，恰好会藏起契约要拒绝的那个输入。
    if (!SEED_PATTERN.test(draftSeed)) {
      setFieldError(
        '宇宙种子必须是十进制 u64：不能为 0，不能包含空白、正负号或前导零，也不能是别的进制。',
      );
      return;
    }
    setFieldError(null);
    if (draftSeed === committedSeed) {
      // 同一个 seed，同一个第一页：这是一次显式重读，不是空操作。
      reload();
      return;
    }
    setCommittedSeed(draftSeed);
  };

  const systems = visibleSystems(state);
  const page = state.status === 'ready' ? state.page : null;

  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="studio-universe">
      <header className="studio__header">
        <p className="studio__kicker">观测</p>
        <h1>星图</h1>
        <p className="studio__subtitle">
          只读星图 · <code>universe_map</code>{' '}
          <span className="studio__subtitle-note">
            （每次调用按种子重新生成，不缓存、不写入；行星详情不在本页）
          </span>
        </p>
      </header>

      <section className="panel" data-testid="panel-universe-map">
        <h2>宇宙</h2>
        <p className="panel__note">
          种子决定整个宇宙。每页最多 {UNIVERSE_MAP_MAX_LIMIT} 个系统，翻页只使用上一页返回的{' '}
          <code>next_cursor</code>。
        </p>

        <form className="seed-form" data-testid="universe-seed-form" onSubmit={submit}>
          <label className="seed-form__label" htmlFor="universe-seed-input">
            宇宙种子
          </label>
          <input
            id="universe-seed-input"
            className="seed-form__input"
            data-testid="universe-seed-input"
            type="text"
            inputMode="numeric"
            autoComplete="off"
            spellCheck={false}
            value={draftSeed}
            onChange={(event) => {
              setDraftSeed(event.target.value);
            }}
          />
          <button type="submit" className="button" data-testid="universe-seed-submit">
            查询
          </button>
          <p className="hint seed-form__hint">
            十进制 u64，例如 <code>1</code>；<code>0</code> 表示“没有宇宙”，会被拒绝。
          </p>
        </form>

        {fieldError === null ? null : (
          <p className="error-line" data-testid="universe-seed-field-error" role="alert">
            <span className="error-line__label">种子不合法</span>
            {fieldError}
          </p>
        )}

        <PanelStatus
          panel="universe-map"
          state={state}
          loadingText="正在生成星图…"
          // 与叙事面板的空态刻意写得不一样：那边是“世界的旁路库还没有散文”，
          // 这边是“这个种子真的没有系统”。两者都不是失败，但不是同一件事。
          emptyText="这个种子没有系统：后端为该种子生成了一个空的宇宙。注意这和叙事面板的空态不同——那边说的是还没有模型散文，这里说的是星图里没有系统。"
          onReload={reload}
        />

        {page === null ? null : (
          <>
            <dl className="facts" data-testid="universe-totals">
              <div className="facts__row">
                <dt>系统</dt>
                <dd data-testid="universe-total-systems">{page.totals.systems}</dd>
              </div>
              <div className="facts__row">
                <dt>行星</dt>
                <dd data-testid="universe-total-planets">{page.totals.planets}</dd>
              </div>
              <div className="facts__row">
                <dt>LOD</dt>
                <dd data-testid="universe-total-lods">
                  full {page.totals.full} · reduced {page.totals.reduced} · aggregate{' '}
                  {page.totals.aggregate}
                </dd>
              </div>
              <div className="facts__row">
                <dt>生成器版本</dt>
                <dd data-testid="universe-generator-version">{page.generator_version}</dd>
              </div>
              <div className="facts__row">
                <dt>数据集版本</dt>
                <dd data-testid="universe-dataset-version">{page.dataset_version}</dd>
              </div>
            </dl>
          </>
        )}

        {page !== null && page.truncated_planets > 0 ? (
          <p className="state-card state-card--warn" data-testid="universe-truncated" role="status">
            本页为放入体积预算丢掉了 {page.truncated_planets} 颗行星。这是后端如实上报的截断，行数不等于宇宙真实大小。
          </p>
        ) : null}

        {systems.length > 0 ? (
          <>
            <p className="panel__note" data-testid="universe-legend">
              图例：行星圆点按 <code>kind</code> 上色（岩质 / 气态巨行星 / 冰 / 海洋 / 贫瘠），
              圆点描边按 <code>lod</code> 区分（实线 full · 虚线 reduced · 点线 aggregate），
              轨道环只是示意；「有生命」单独标字，恒星光晕颜色按光谱型。
            </p>
            <GalaxyView key={committedSeed} systems={systems} />
          </>
        ) : null}

        <UniversePager state={state} onLoadMore={loadMore} canLoadMore={canLoadMore(state)} />
      </section>
    </main>
  );
}

interface UniversePagerProps {
  readonly state: UniverseMapState;
  readonly onLoadMore: () => void;
  readonly canLoadMore: boolean;
}

function UniversePager({ state, onLoadMore, canLoadMore }: UniversePagerProps) {
  if (state.status !== 'ready') {
    return null;
  }

  return (
    <div className="pager">
      <span className="pager__count" data-testid="universe-map-loaded-count">
        已加载 {state.systems.length} 个系统 · 第 {state.pagesLoaded} 页
      </span>
      {state.nextCursor === null ? (
        <span className="pager__end" data-testid="universe-map-all-loaded">
          已到末尾
        </span>
      ) : (
        <button
          type="button"
          className="button"
          data-testid="universe-map-load-more"
          onClick={onLoadMore}
          disabled={!canLoadMore}
        >
          {state.isLoadingMore ? '正在加载下一页…' : '加载更多'}
        </button>
      )}
    </div>
  );
}
