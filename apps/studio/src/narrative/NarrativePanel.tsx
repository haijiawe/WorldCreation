/**
 * 叙事面板（JOB-0025）：模型说了什么，放在世界旁边，不混进世界。
 *
 * `docs/05-domain-runtime-contracts.md` §9.6 把记录拆成两层：权威层是
 * `WorldState`（事实，`state_hash` 覆盖，回放确定），表演层就是这个面板——
 * 模型针对“世界已经接受的提案”写下的句子，存在 `narrative.sqlite`，
 * 不受任何世界哈希覆盖。
 *
 * 三件事因此在标记里始终可见：
 *
 *   1. 标题与说明写着 **模型嗓音（旁路存储），不是世界状态**。散文不是事实：
 *      调用方不能把“河水很高”当成世界取值，因为模拟里没有任何东西依赖它。
 *   2. 每一条散文都带一个完整性徽章：`text_hash` 与 `blake3(text)` 一致时写
 *      「校验通过」；不一致时写「可能已被修改」，而**文字照原样显示**——藏起来
 *      比显示更糟，读者需要看到旁路文件里到底有什么。
 *   3. 空态说的是“旁路库里还没有散文”，不是“世界是空的”。旁路库读不出来时
 *      走错误卡，所以打不开的数据库永远不会伪装成一个安静的世界。
 *
 * 面板是只读的：它不持有世界状态、不全局缓存，只发一种请求（`narrative_query`）。
 *
 * # 编年史：按 tick 分组的时间轴
 *
 * 散文按 `tick` 分组，最新的 tick 在最上面，组内按 `sequence` 升序——这是
 * `chronicle.ts` 的纯排序，拿来就能断言。左轴写 tick 与这一组的条数，右轴
 * 是这一组的散文。每组有一个「只看 tick N」按钮，把筛选立刻设成该 tick；
 * 这比让读者自己把数字敲进输入框更不容易读错范围。
 *
 * # 读取范围是可见的
 *
 *   * `tick` —— 一个被观察过的 tick，留空＝整个世界。
 *   * `limit` —— 要读取的行数，留空＝宿主默认 200；宿主是**截断而不是报错**
 *     （0 与“超过 1000”都表示 1000 上限，见 `app_api::narrative_limit`），
 *     所以这里也不把过大的 limit 当错误。上限 1000 与默认 200 两个数字常驻
 *     在 `narrative-limit-note` 上，因为它们决定了“你看到的不是全部”。
 *
 * `limit` 截断的是**最早的** N 条：存储层 `rows_for_world` 为
 * `ORDER BY tick ASC, sequence ASC`，`narrative_batch_inner` 取回后直接
 * `truncate(limit)`。界面因此说“前 N 条”而不是“最近 N 条”，并给出唯一诚实的
 * 补救：用最新那一组的「只看 tick N」按钮把范围落到最近的 tick 上。要真的
 * 支持“最近 N 条”，得先让宿主提供倒序或尾部读取参数——那不是这个面板能编的。
 *
 * 两个字段都在请求离开页面之前校验：非数字、负数、小数会被行内提示拒绝，
 * `queryNarrative` 根本不会被调用——把笔误渲染成后端故障，讲的是错误的故事。
 *
 * # 线缆里没有的东西
 *
 * §3.2 的 `NarrativeRowDto` 故意比存储层窄：没有 `kind`、没有 `subject`
 * （见 `crates/app-api/src/narrative.rs` 的 “a reader does not need”）。所以
 * 这个面板只显示 tick、sequence、被接受提案的 id 与正文——真正存在的字段——
 * 并且**不显示事件类型**，也不从 `proposal_id` 去猜一个。界面上写明这一点
 * （`narrative-kind-note`），免得读者以为“没显示类型”是排版省略。
 */
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';

import type { NarrativeBatch, NarrativeClient, NarrativeRow } from './client';
import { DEFAULT_NARRATIVE_LIMIT, MAX_NARRATIVE_LIMIT } from './client';
import { groupRowsByTick, sequenceRange } from './chronicle';
import { explainNarrativeError } from './errors';
import { PanelStatus } from '../pages/panelStates';
import type { ProjectionFailure } from '../projection/errors';
import './narrative.css';

export type NarrativePanelState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready'; readonly batch: NarrativeBatch }
  | { readonly status: 'error'; readonly failure: ProjectionFailure };

/** 面板当前读取所用的作用域；`null` 表示「无过滤」。 */
export interface NarrativeScope {
  readonly tick: number | null;
  readonly limit: number | null;
}

export interface NarrativePanelProps {
  readonly client: NarrativeClient;
  /**
   * 要读取的世界；每条请求都归属于它。省略（或留空）表示
   * 页面没有选中世界：此时面板显示“选择一个世界”的
   * 提示，并且什么都不发——这里没有有意义的无 id 读取，因为
   * 面板是按选中的世界挂载的，而不是为 host 当前打开的那个。
   */
  readonly worldId?: string;
  /**
   * 要读取的 tick。`null`/省略表示读取整个世界（§3.1），这正是
   * 页面默认显示的内容：这个面板是历史，不是快照。这只是
   * *初始*范围；下面的表单随后会改变它。
   */
  readonly tick?: number | null;
  /** 初始页大小提示；宿主会把它夹到 200/1000（§3.1）。 */
  readonly limit?: number | null;
}

/**
 * 读取窗口的可选值（10/20/50/100 条）。
 *
 * 这几个数是常用的读取窗口，不是宿主的限制（上限是 1000）；选一个就等于把
 * `limit` 设成它，仍然走同一个 `narrative_query`。
 *
 * # 为什么这里不叫「最近 N 条」
 *
 * `world-store` 的 `rows_for_world` 是 `ORDER BY tick ASC, sequence ASC`，而
 * `app-api` 的 `narrative_batch_inner` 取回后直接 `rows.truncate(limit)`：
 * 于是 `limit = N` 拿到的是**最早的** N 条，不是最新的 N 条。把选择器标成
 * 「最近 N 条」会是一句假话——读者会以为自己在看最新的事，实际看到的是开头。
 * 所以标签写“前 N 条”，并额外说明顺序；想看最近发生的事，用时间轴最新一组
 * 的「只看 tick N」按钮（宿主没有“倒序/尾部读取”这个参数，界面不能假装有）。
 */
const RECENT_CHOICES = [10, 20, 50, 100] as const;

/** 一个过滤字段被解析成了什么，或者它为何被拒绝。 */
type FilterField =
  | { readonly ok: true; readonly value: number | null }
  | { readonly ok: false; readonly message: string };

/**
 * 解析一个范围字段。
 *
 * 空表示“无过滤”，不是零：host 把缺席的键读作 `None`，而
 * `tick = 0` 是一个真实的 tick（世界的第一次观测），所以把两者
 * 混为一谈会悄悄读错范围。
 *
 * 校验先用正则再用 `Number()`，因为 `Number('')` 是 `0`，
 * `Number(' 12 ')` 是 `12`：前者会把“无过滤”变成 tick 零，
 * 后者则会接受用户看不见的补白。只有 `0` 和
 * 以数字为前缀的正整数能通过；`-5`、`1.5`、`1e3` 和 `abc` 都在这里
 * 被拒绝，而不是发给 host 让它带上 correlation id 再拒绝。
 */
function parseScopeField(raw: string, field: 'tick' | 'limit'): FilterField {
  const trimmed = raw.trim();
  if (trimmed === '') {
    return { ok: true, value: null };
  }
  if (!/^\d+$/.test(trimmed)) {
    return {
      ok: false,
      message:
        field === 'tick'
          ? `tick “${trimmed}” 不是非负整数：留空读取整个世界，或填一个 0 以上的整数。这个请求没有发出去。`
          : `limit “${trimmed}” 不是非负整数：留空使用默认 ${DEFAULT_NARRATIVE_LIMIT}，或填一个 0 以上的整数（填 0 表示上限 ${MAX_NARRATIVE_LIMIT}）。这个请求没有发出去。`,
    };
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value)) {
    return {
      ok: false,
      message:
        field === 'tick'
          ? `tick “${trimmed}” 超出安全整数范围，无法精确表示：换一个小一点的 tick。这个请求没有发出去。`
          : `limit “${trimmed}” 超出安全整数范围：最多 ${MAX_NARRATIVE_LIMIT}，填 0 表示上限 ${MAX_NARRATIVE_LIMIT}。这个请求没有发出去。`,
    };
  }
  return { ok: true, value };
}

/** 把当前 `limit` 映射到「读取前 N 条」的选项值；不在预设里就算自定义。 */
function recentChoiceValue(limit: number | null): string {
  if (limit === null) {
    return 'default';
  }
  return RECENT_CHOICES.some((choice) => choice === limit) ? String(limit) : 'custom';
}

export function NarrativePanel({
  client,
  worldId,
  tick = null,
  limit = null,
}: NarrativePanelProps) {
  const [state, setState] = useState<NarrativePanelState>({ status: 'loading' });
  /** * 已生效的范围；只有通过校验的表单提交才会替换它。 */
  const [scope, setScope] = useState<NarrativeScope>({ tick, limit });
  /** * 两个输入的原始文本，好让拒绝能准确说出被键入的内容。 */
  const [draftTick, setDraftTick] = useState(tick === null ? '' : String(tick));
  const [draftLimit, setDraftLimit] = useState(limit === null ? '' : String(limit));
  const [filterError, setFilterError] = useState<string | null>(null);
  /** * 单调递增的 token：只有仍是最新的响应才会被应用。 */
  const tokenRef = useRef(0);

  const scoped = worldId !== undefined && worldId.trim() !== '';

  const run = useCallback(async (): Promise<void> => {
    if (!scoped) {
      // 没有世界就不读：作废一切仍在途的请求并停下。
      tokenRef.current += 1;
      return;
    }
    const token = tokenRef.current + 1;
    tokenRef.current = token;
    setState({ status: 'loading' });

    try {
      const batch = await client.queryNarrative({
        worldId,
        tick: scope.tick,
        limit: scope.limit,
      });
      if (tokenRef.current !== token) {
        return;
      }
      setState(batch.rows.length === 0 ? { status: 'empty' } : { status: 'ready', batch });
    } catch (error: unknown) {
      if (tokenRef.current !== token) {
        return;
      }
      setState({ status: 'error', failure: explainNarrativeError(error) });
    }
  }, [client, scoped, worldId, scope.tick, scope.limit]);

  useEffect(() => {
    void run();
    // 卸载时作废在途响应：迟到的答案绝不能给
    // 已经不在的面板设置状态（切换世界会卸载这个面板）。
    return () => {
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run();
  }, [run]);

  const applyScope = useCallback(
    (event: FormEvent<HTMLFormElement>): void => {
      event.preventDefault();
      const tickResult = parseScopeField(draftTick, 'tick');
      const limitResult = parseScopeField(draftLimit, 'limit');
      if (!tickResult.ok) {
        setFilterError(tickResult.message);
        return;
      }
      if (!limitResult.ok) {
        setFilterError(limitResult.message);
        return;
      }
      setFilterError(null);
      setScope({ tick: tickResult.value, limit: limitResult.value });
    },
    [draftTick, draftLimit],
  );

  /**
   * 「读取前 N 条」：立刻按 N 重新读取，不要求再点一次提交按钮。
   *
   * 它改的是同一个 `limit` 字段，所以输入框里的文字也一起同步，免得出现
   * “选了下拉框但输入框还写着旧数字”的矛盾界面。
   */
  const chooseRecent = useCallback((raw: string): void => {
    if (raw === 'custom') {
      return;
    }
    const nextLimit = raw === 'default' ? null : Number(raw);
    setFilterError(null);
    setDraftLimit(nextLimit === null ? '' : String(nextLimit));
    setScope((previous) => ({ tick: previous.tick, limit: nextLimit }));
  }, []);

  /**
   * 「只看 tick N」：时间轴每一组都能把筛选直接落到自己身上。
   *
   * 只改 tick，保留当前 limit——读者往往刚选了“前 50 条”，跳到某个 tick
   * 时不该把这个窗口悄悄重置。
   */
  const jumpToTick = useCallback((nextTick: number): void => {
    setFilterError(null);
    setDraftTick(String(nextTick));
    setScope((previous) => ({ tick: nextTick, limit: previous.limit }));
  }, []);

  return (
    <section className="panel chronicle" data-testid="panel-narrative">
      <h2>模型嗓音（旁路存储）</h2>
      <p className="panel__note" data-testid="narrative-scope-note">
        <strong>这里的文字是模型嗓音（旁路存储），不是世界状态。</strong>{' '}
        它们来自 <code>narrative.sqlite</code>，是模型对“世界已经接受的提案”的描述，不进入{' '}
        <code>WorldState</code>、不参与 <code>state_hash</code>、也不参与确定性回放；左边三块投影才是世界事实。
      </p>
      <p className="panel__note" data-testid="narrative-kind-note">
        这里<strong>不显示事件类型</strong>：宿主的 <code>NarrativeRowDto</code>（§3.2）只给 tick、sequence、
        <code>proposal_id</code>、正文与 <code>text_hash</code>，<strong>没有 kind 与 subject 字段</strong>。
        所以面板不按类型分组、不猜类型，也不从 <code>proposal_id</code> 推断一个出来——那会是编造。
      </p>
      <p className="panel__note chronicle__limit-note" data-testid="narrative-limit-note">
        读取的是旁路库里的散文，不是世界状态：每次最多 {MAX_NARRATIVE_LIMIT} 条（宿主上限），
        留空时默认 {DEFAULT_NARRATIVE_LIMIT} 条。下面的“共 N 条”是旁路库自己报的总数，
        和这次实际返回的行数是两件事。
      </p>
      <p className="panel__note chronicle__order-note" data-testid="narrative-order-note">
        <strong>limit 截断的是最早的 N 条，不是最新的 N 条</strong>：宿主按{' '}
        <code>tick</code> 升序返回（<code>ORDER BY tick ASC, sequence ASC</code>），再由{' '}
        <code>limit</code> 截尾。所以这里说的是“前 N 条”；想看最近发生的事，用时间轴最新一组
        的「只看 tick N」按钮把范围落到那个 tick——宿主目前没有倒序或尾部读取的参数。
      </p>

      {scoped ? (
        <form className="narrative__filters" data-testid="narrative-filters" onSubmit={applyScope}>
          <label className="narrative__label" htmlFor="narrative-tick-input">
            tick
          </label>
          <input
            id="narrative-tick-input"
            className="narrative__input"
            data-testid="narrative-tick-input"
            type="text"
            inputMode="numeric"
            autoComplete="off"
            placeholder="留空＝整个世界"
            value={draftTick}
            onChange={(event) => {
              setDraftTick(event.target.value);
              setFilterError(null);
            }}
          />
          <label className="narrative__label" htmlFor="narrative-limit-input">
            limit
          </label>
          <input
            id="narrative-limit-input"
            className="narrative__input"
            data-testid="narrative-limit-input"
            type="text"
            inputMode="numeric"
            autoComplete="off"
            placeholder={`留空＝默认 ${DEFAULT_NARRATIVE_LIMIT}`}
            value={draftLimit}
            onChange={(event) => {
              setDraftLimit(event.target.value);
              setFilterError(null);
            }}
          />
          <label className="narrative__label" htmlFor="narrative-recent-select">
            读取前
          </label>
          <select
            id="narrative-recent-select"
            className="narrative__select"
            data-testid="narrative-recent-select"
            value={recentChoiceValue(scope.limit)}
            onChange={(event) => {
              chooseRecent(event.target.value);
            }}
          >
            <option value="default">默认（前 {DEFAULT_NARRATIVE_LIMIT} 条）</option>
            {RECENT_CHOICES.map((choice) => (
              <option key={choice} value={String(choice)}>
                前 {choice} 条
              </option>
            ))}
            <option value="custom" disabled>
              自定义（用输入框）
            </option>
          </select>
          <button type="submit" className="button" data-testid="narrative-apply">
            按筛选读取
          </button>
          <p className="narrative__hint" data-testid="narrative-filter-hint">
            tick 留空读整个世界；limit 留空用默认 {DEFAULT_NARRATIVE_LIMIT}，最多 {MAX_NARRATIVE_LIMIT}
            （超过会被后端截断，不是报错）。
          </p>
          {filterError === null ? null : (
            <p className="narrative__error" data-testid="narrative-filter-error" role="alert">
              {filterError}
            </p>
          )}
        </form>
      ) : null}

      {scoped ? (
        <PanelStatus
          panel="narrative"
          state={state}
          loadingText="正在读取模型嗓音…"
          emptyText={`旁路库里还没有模型散文：世界刚开局时这很正常——这个世界还没有产生被接受的提案，或者模型还没写过。这不是查询失败，也不是世界为空（世界状态在左边的投影里）。注意读取窗口受 limit 限制（默认 ${DEFAULT_NARRATIVE_LIMIT} 条、上限 ${MAX_NARRATIVE_LIMIT} 条），所以“这一页没有”不等于“旁路库里没有”；这里显示的空态是宿主真的返回了 0 行。`}
          onReload={reload}
        />
      ) : (
        <p className="panel__state" data-testid="narrative-choose-world" aria-live="polite">
          还没有选择世界：先在左上角的世界列表里选一个，这个面板再读它的旁路叙事库。
          没有选中世界就没有可读的 <code>narrative.sqlite</code>，所以这里不会发查询，也不是查询失败。
        </p>
      )}

      {scoped && state.status === 'ready' ? (
        <>
          <NarrativeSummary batch={state.batch} onReload={reload} />
          <Chronicle batch={state.batch} onJumpToTick={jumpToTick} />
        </>
      ) : null}
    </section>
  );
}

function NarrativeSummary({ batch, onReload }: { readonly batch: NarrativeBatch; readonly onReload: () => void }) {
  const tampered = batch.rows.filter((row) => !row.intact).length;
  return (
    <div className="pager" data-testid="narrative-summary">
      <span className="pager__count" data-testid="narrative-total">
        共 {batch.total} 条{batch.tick === null ? '（整个世界）' : `（tick ${batch.tick}）`}
        {batch.truncated ? `，已显示前 ${batch.rows.length} 条` : '，已全部显示'}
      </span>
      {batch.truncated ? (
        <p className="pager__notice" data-testid="narrative-truncated">
          这次只返回了前 {batch.rows.length} 条（共 {batch.total} 条）：这是本次读取的条数上限，不是旁路库只有这么多。
          把 limit 调大再读一次就能看到更多（最多 {MAX_NARRATIVE_LIMIT}；留空使用默认 {DEFAULT_NARRATIVE_LIMIT}），
          下面的计数不会因为翻页而变小。
        </p>
      ) : null}
      {tampered > 0 ? (
        <p className="pager__notice" data-testid="narrative-tampered-banner">
          有 {tampered} 条散文与它自己的 {`text_hash`} 不一致（可能已被修改）：这几条旁路记录不可信。
          世界状态不受影响——散文不进入 <code>WorldState</code>，也不参与世界哈希。
        </p>
      ) : null}
      <button type="button" className="button" data-testid="narrative-reload" onClick={onReload}>
        重新读取
      </button>
    </div>
  );
}

/**
 * 编年史：按 tick 分组的时间轴。
 *
 * 分组与排序全部来自 `groupRowsByTick`，这里只负责摆放——于是“最新的 tick
 * 在最上面”“组内按 sequence 升序”这两条是纯函数的性质，可以被单元测试直接
 * 盯住，而不必通过渲染去反推。
 */
function Chronicle({
  batch,
  onJumpToTick,
}: {
  readonly batch: NarrativeBatch;
  readonly onJumpToTick: (tick: number) => void;
}) {
  const groups = useMemo(() => groupRowsByTick(batch.rows), [batch.rows]);

  return (
    <div className="chronicle__timeline" data-testid="narrative-rows">
      {groups.map((group) => {
        const span = sequenceRange(group.rows);
        return (
          <section
            className="chronicle__group"
            data-testid={`chronicle-group-${group.tick}`}
            key={group.tick}
          >
            <div className="chronicle__axis">
              <span className="chronicle__tick" data-testid={`chronicle-tick-${group.tick}`}>
                tick {group.tick}
              </span>
              <span className="chronicle__span" data-testid={`chronicle-span-${group.tick}`}>
                {group.rows.length} 条
                {span === null ? '' : ` · sequence ${span.first}–${span.last}`}
              </span>
              <button
                type="button"
                className="button button--small"
                data-testid={`chronicle-jump-${group.tick}`}
                onClick={() => {
                  onJumpToTick(group.tick);
                }}
                title={`把筛选设成 tick ${group.tick}，只读这一组`}
              >
                只看 tick {group.tick}
              </button>
            </div>
            <ol className="chronicle__rows">
              {group.rows.map((row) => (
                <NarrativeRowItem key={`${row.tick}-${row.sequence}`} row={row} />
              ))}
            </ol>
          </section>
        );
      })}
    </div>
  );
}

/**
 * 一条散文。
 *
 * 完整性徽章是**常驻**的：校验通过也写出来，否则“没有徽章”会同时表示
 * “通过了”和“这个界面忘了校验”。徽章外层固定用 `narrative-integrity-<id>`
 * 这个 testid，被篡改时内层再挂 `narrative-tampered-<id>`（既有断言用的 id）。
 */
function NarrativeRowItem({ row }: { readonly row: NarrativeRow }) {
  const id = `${row.tick}-${row.sequence}`;
  return (
    <li
      className="rows__item chronicle__row"
      data-testid={`narrative-row-${id}`}
      data-intact={row.intact}
    >
      <div className="rows__head">
        <span className="chronicle__seq" data-testid={`narrative-sequence-${id}`}>
          #{row.sequence}
        </span>
        <span className="rows__title narrative__text chronicle__text" data-testid={`narrative-text-${id}`}>
          {row.text}
        </span>
        <span
          className="chronicle__integrity"
          data-testid={`narrative-integrity-${id}`}
          data-intact={row.intact}
        >
          {row.intact ? (
            <span className="badge badge--alive">校验通过</span>
          ) : (
            <span className="badge badge--dead" data-testid={`narrative-tampered-${id}`}>
              可能已被修改
            </span>
          )}
        </span>
      </div>
      <p className="rows__meta">
        tick <span className="facts__u64">{row.tick}</span> · sequence{' '}
        <span className="facts__u64">{row.sequence}</span> · 提案{' '}
        <span className="facts__path" data-testid={`narrative-proposal-${id}`}>
          {row.proposal_id}
        </span>
      </p>
      <p className="rows__meta">
        内容哈希{' '}
        <span className="facts__path" data-testid={`narrative-hash-${id}`}>
          {row.text_hash}
        </span>
      </p>
    </li>
  );
}