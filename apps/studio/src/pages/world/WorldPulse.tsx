/**
 * 「此刻」：世界页的首屏。
 *
 * ## 它要回答的问题
 *
 * 改动之前，世界页一进来是「生灵」页签：一张表格，第一页可能有 25 行数字。
 * 数字是真实的，但读者要自己从表格里推断「世界是不是在动、刚才发生了什么」。
 * 这一屏把那个推断替读者做完，并且**只用已经取到的数据**：
 *
 * 1. **判词**：一句话说清世界现在的状态——还没推进 / 正在推进 / 投影落后 / 读不出来。
 * 2. **概览卡**：判词的证据（tick、日历、revision、生灵数、地点数）。原来它固定在
 *    页签区上方、任何分区都占一块屏；现在它只在「此刻」出现，因为「世界条」已经
 *    常驻显示 tick / 日历 / 生灵数 / 地点数（见 `world/WorldBar.tsx`）——同一组数字
 *    不该在每一屏重复画两遍。
 * 3. **最近发生的**：`event_feed` 里 sequence 最大的 3 条，附「查看全部事件」。
 * 4. **分区地图**：六个分区各自回答什么问题。这是把信息架构显式化——不写出来，
 *    读者只能靠点。
 *
 * ## 为什么不新增查询
 *
 * 判词用 `world_overview`，最近事件用 `event_feed`：两者都由 `WorldFrame` 已经
 * 持有（世界条与概览卡共用同一个查询）。这一屏**不引入任何新 invoke**，
 * 所以它不会让「切到世界页就多发一轮请求」这件事变糟，也不会改变测试里的调用计数。
 *
 * ## 诚实边界
 *
 * - 概览读不出来时，判词只说「暂缺」并指向下面的概览卡，**不重复画一张错误卡**：
 *   同一份失败在一屏里出现两次，读者会以为是两处不同的故障。
 * - `event_feed` 是游标分页，概览也没有事件总数字段，所以这里只说「最近 N 条」，
 *   从不声称「一共只有 N 条」。
 * - 推进（`advance_world`）不在本页实现：外壳没接就明确标注未接入，不放假按钮。
 */
import type { EventRow, WorldOverviewRow } from '@worldcreation/contracts';

import { PanelStatus } from '../panelStates';
import type { PanelStatus as PanelStatusKind } from '../useProjectionPanel';
import { panelRows, type PanelState } from '../useProjectionPanel';
import { OverviewGrid } from './OverviewGrid';
import { compareU64, formatCalendar } from './format';
import { WORLD_SECTIONS, WORLD_SECTION_GROUPS, type WorldSectionId } from './sections';
import { eventEmptyCopy, projectionHealth } from './states';

/** 判词的种类：决定颜色与「这一屏该不该给行动」。 */
export type PulseVerdictKind =
  | 'loading'
  | 'unavailable'
  | 'world-fresh'
  | 'revision-behind'
  | 'running';

export interface PulseVerdict {
  readonly kind: PulseVerdictKind;
  /** 一句话判词（首屏最大那一行）。 */
  readonly line: string;
  /** 判词依据：把数字摊开，读者不必去别处核对。 */
  readonly detail: string;
}

/**
 * 由概览的五态 + 概览行推出判词。
 *
 * 纯函数，输入只有状态与行：没有 Date.now、没有随机、没有副作用。
 * `status` 与 `row` 都要传，是因为「ready 但 0 行」与「empty」都得说成同一种
 * 「没有可读的概览」——判定依据是行本身，而不是调用方记没记住。
 */
export function pulseVerdict(status: PanelStatusKind, row: WorldOverviewRow | null): PulseVerdict {
  if (status === 'loading') {
    return {
      kind: 'loading',
      line: '正在读这个世界的状态…',
      detail: '判词要等 world_overview 回来才能说；下面的概览卡会与它一起就绪。',
    };
  }
  if (status === 'error' || status === 'backpressure') {
    return {
      kind: 'unavailable',
      line: '概览读不出来，判词暂缺。',
      detail:
        '这里不猜一个状态出来：原因、错误码与重试动作都在下面的概览卡里，本屏不重复画一遍。',
    };
  }
  if (row === null) {
    return {
      kind: 'unavailable',
      line: '没有可读的世界概览。',
      detail: 'world_overview 这一页没有行：下面的概览卡会说明它是「空」还是「失败」，本屏不替你下结论。',
    };
  }
  const health = projectionHealth(row);
  if (health.kind === 'tick-zero') {
    return {
      kind: 'world-fresh',
      line: '世界还没开始推进（tick 0）。',
      detail:
        '世界已经创建，但一个 tick 都还没提交：所以事件流、分层视图里除了初始数据不会有别的。这不是加载失败。',
    };
  }
  if (health.kind === 'revision-behind') {
    return {
      kind: 'revision-behind',
      line: `世界在推进 · ${formatCalendar(row.calendar)}`,
      detail: `tick ${row.tick} · 但读到的投影 revision ${health.revision} 落后于 tick：这是只读视图过期，不代表世界丢了 tick；世界条上会给出刷新提示。`,
    };
  }
  return {
    kind: 'running',
    line: `世界在推进 · ${formatCalendar(row.calendar)}`,
    detail: `tick ${row.tick} · ${row.being_count} 个生灵（${row.alive_count} 存活）· ${row.location_count} 个地点 · 投影 revision ${row.revision} 不小于 tick：读到的是最新提交后的视图。`,
  };
}

export interface WorldPulseProps {
  /** 概览的查询状态（与世界条共用同一份）。 */
  readonly overview: PanelState<WorldOverviewRow>;
  readonly onReloadOverview: () => void;
  /** 事件流的查询状态（与「事件」分区共用同一份）。 */
  readonly events: PanelState<EventRow>;
  readonly onReloadEvents: () => void;
  /** 切到某个分区。首屏的地图与「查看全部事件」都走它。 */
  readonly onOpenSection: (id: WorldSectionId) => void;
  /** 外壳是否接入了推进动作；没接入就老实标注，不放假按钮。 */
  readonly advanceConfigured: boolean;
}

export function WorldPulse({
  overview,
  onReloadOverview,
  events,
  onReloadEvents,
  onOpenSection,
  advanceConfigured,
}: WorldPulseProps) {
  const row = overview.status === 'ready' ? overview.rows[0] ?? null : null;
  const verdict = pulseVerdict(overview.status, row);
  const emptiness = eventEmptyCopy(row);
  const latest = latestEvents(panelRows(events), PULSE_PREVIEW_LIMIT);

  return (
    <div className="world-pulse" data-testid="panel-world-pulse">
      <section className="panel world-panel world-pulse__verdict-panel">
        <h2>此刻</h2>
        <p className="panel__note">
          判词读 <code>world_overview</code>，「最近发生的」读 <code>event_feed</code>
          · 两者都是本页已持有的查询，这一屏不额外发请求。
        </p>
        {/*
         * 判词不是 live region：它随查询结果变化，读屏用户通过「重新加载」按钮
         * 主动触发时才需要被告知，用 role="status" 会把首屏加载的两三次变化
         * 全部念出来。概览与事件流各自的错误/背压卡才是 live 的。
         */}
        <p
          className="world-pulse__verdict"
          data-testid="world-pulse-verdict-line"
          data-kind={verdict.kind}
        >
          {verdict.line}
        </p>
        <p className="world-pulse__detail" data-testid="world-pulse-verdict-detail">
          {verdict.detail}
        </p>
        <p className="world-pulse__honesty" data-testid="world-pulse-honesty">
          {advanceConfigured
            ? '推进动作由世界条提供（advance_world 是唯一的写命令）。本屏只读。'
            : '推进（advance_world）在当前外壳未接入：世界条会显示「未接入」占位，本页不提供假按钮。'}
        </p>
      </section>

      {/* 判词的证据：概览卡只在「此刻」出现，世界条已经常驻显示同一组数字。 */}
      <OverviewGrid state={overview} onReload={onReloadOverview} />

      <section className="panel world-panel world-pulse__events" data-testid="world-pulse-events">
        <h2>最近发生的</h2>
        <p className="panel__note">
          view <code>event_feed</code> · 只显示已加载页里 sequence 最大的 3 条；
          概览不提供事件总数，所以这里也不会声称「一共只有这几条」。
        </p>
        <PanelStatus
          panel="world-pulse-events"
          state={events}
          loadingText="正在读事件流…"
          emptyText={emptiness.text}
          onReload={onReloadEvents}
        />
        {events.status === 'empty' ? (
          <p
            className="world-notice world-notice--info"
            data-testid="world-pulse-events-empty-reason"
            data-reason={emptiness.kind}
          >
            {emptiness.detail}
          </p>
        ) : null}
        {latest.length > 0 ? (
          <ol className="rows rows--feed" data-testid="world-pulse-event-rows">
            {latest.map((event) => (
              <li className="rows__item" key={event.sequence} data-testid={`pulse-event-row-${event.sequence}`}>
                <div className="rows__head">
                  <span className="rows__title" data-testid={`pulse-event-summary-${event.sequence}`}>
                    {event.summary}
                  </span>
                  <span className="badge" data-testid={`pulse-event-kind-${event.sequence}`}>
                    {event.kind}
                  </span>
                </div>
                <p className="rows__meta">
                  tick <span className="facts__u64">{event.tick}</span> · sequence{' '}
                  <span className="facts__u64">{event.sequence}</span> · 地点{' '}
                  <span className="facts__path" data-testid={`pulse-event-place-${event.sequence}`}>
                    {event.place_id === null ? '与地点无关' : (event.place_name ?? event.place_id)}
                  </span>
                </p>
              </li>
            ))}
          </ol>
        ) : null}
        <button
          type="button"
          className="world-pulse__link"
          data-testid="world-pulse-open-events"
          onClick={() => {
            onOpenSection('events');
          }}
        >
          查看全部事件（可翻页）
        </button>
      </section>

      {/*
       * 分区地图：把「这一页有哪几块、各自回答什么」写出来。
       * 这些是**真按钮**（不是说明文字），点了就切分区——地图与实际导航必须是同一份清单，
       * 否则地图会指向不存在的分区（清单见 `sections.ts`）。
       *
       * 分组名也画出来：页签条上的分隔线只是视觉提示，读屏用户拿不到「这几项是一类」，
       * 这里用文字补上，两处读的是同一份 `WORLD_SECTION_GROUPS`。
       */}
      <nav className="world-map" aria-label="分区导航" data-testid="world-section-map">
        <h2 className="world-map__title">去哪儿看</h2>
        {WORLD_SECTION_GROUPS.map((group) => {
          const sections = WORLD_SECTIONS.filter((section) => section.group === group.id);
          if (sections.length === 0) {
            return null;
          }
          return (
            <div className="world-map__group" key={group.id} data-testid={`world-map-group-${group.id}`}>
              <h3 className="world-map__group-title">{group.label}</h3>
              <ul className="world-map__list">
                {sections.map((section) => {
                  const descriptionId = `world-map-desc-${section.id}`;
                  return (
                    <li className="world-map__item" key={section.id}>
                      <button
                        type="button"
                        className="world-map__button"
                        data-testid={`world-map-${section.id}`}
                        aria-describedby={descriptionId}
                        onClick={() => {
                          onOpenSection(section.id);
                        }}
                      >
                        {section.label}
                      </button>
                      <span
                        className="world-map__desc"
                        id={descriptionId}
                        data-testid={`world-map-desc-${section.id}`}
                      >
                        {section.question}
                      </span>
                    </li>
                  );
                })}
              </ul>
            </div>
          );
        })}
      </nav>
    </div>
  );
}

/** 最近事件的预览条数：三行以内，超过就该去「事件」分区翻页了。 */
const PULSE_PREVIEW_LIMIT = 3;

/**
 * 取 sequence 最大的若干条事件。
 *
 * 与 `EventFeedPanel` 用同一个 `compareU64`（BigInt）比较器：sequence 是 u64 十进制
 * 字符串，超过 2^53 后用 `number` 比较会排错。这里只截前 N 条，不改写行内容。
 */
function latestEvents(rows: readonly EventRow[], limit: number): readonly EventRow[] {
  return [...rows].sort((left, right) => compareU64(right.sequence, left.sequence)).slice(0, limit);
}
