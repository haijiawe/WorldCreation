/**
 * 事件流（`event_feed`）：已提交的世界事实，倒序显示。
 *
 * 排序只影响显示顺序：`sequence` 是 u64 十进制字符串，超过 2^53 会丢精度，
 * 所以用 `compareU64`（BigInt）比较，不经过 `number`。取到的行不改写、不外传。
 *
 * 空态不再只有一句「事件流为空」：`eventEmptyCopy` 按概览行把「世界还没推进」
 * 与「这一页没有行」分开说，并把「概览不提供事件总数」这件事写明——不猜数据。
 * 与生灵列表用的是同一条约定（`beingEmptyCopy` + `being-list-empty-reason`），
 * 两个列表的空态结构与类名保持一致，读者不会觉得是两套界面。
 */
import { useMemo } from 'react';

import type { EventRow, WorldOverviewRow } from '@worldcreation/contracts';

import { PanelStatus } from '../panelStates';
import { panelRows, type PanelState } from '../useProjectionPanel';
import { filterEventsByPlace, type EventPlaceFilter } from './eventPlace';
import { compareU64 } from './format';
import { PanelPager } from './PanelPager';
import { eventEmptyCopy } from './states';

export interface EventFeedPanelProps {
  readonly state: PanelState<EventRow>;
  readonly reload: () => void;
  readonly loadMore: () => void;
  /**
   * 概览行只用于解释「为什么空」，不参与排序或筛选；未就绪时为 null。
   *
   * 可选是为了让只关心事件流的调用方（以及既有测试）不必造一份概览行：
   * 不传等价于「概览未就绪」，空态会给保守说法而不是编一个原因。
   */
  readonly overview?: WorldOverviewRow | null;
  /**
   * 地点筛选（从地图带过来的）：只留 `place_id` 落在这一组里的事件。
   *
   * 是纯前端筛选，只作用于已加载的行，所以下面同时写出「命中 / 已加载」两个数字。
   */
  readonly place?: EventPlaceFilter | null;
  readonly onClearPlace?: () => void;
}

export function EventFeedPanel({
  state,
  reload,
  loadMore,
  overview = null,
  place = null,
  onClearPlace,
}: EventFeedPanelProps) {
  const loaded = useMemo(
    () => [...panelRows(state)].sort((left, right) => compareU64(right.sequence, left.sequence)),
    [state],
  );
  const rows = useMemo(() => filterEventsByPlace(loaded, place), [loaded, place]);
  const emptiness = eventEmptyCopy(overview);

  return (
    <section className="panel world-panel" data-testid="panel-event-feed">
      <h2>事件流</h2>
      <p className="panel__note">
        view <code>event_feed</code> · 倒序显示，sequence 用 u64 十进制字符串比较，不经过 number。
        {place === null ? '' : ' 已按地点筛选，只作用于已加载的行。'}
      </p>
      {place === null ? null : (
        <div className="event-filter" data-testid="event-place-filter">
          <span className="event-filter__label">只看</span>
          <span className="event-filter__value" data-testid="event-place-filter-label">
            {place.label}
          </span>
          <span className="event-filter__count" data-testid="event-place-filter-count">
            命中 {rows.length} / 已加载 {loaded.length}
          </span>
          <button
            type="button"
            className="button button--small"
            data-testid="event-place-filter-clear"
            onClick={onClearPlace}
          >
            清除筛选
          </button>
        </div>
      )}
      <PanelStatus
        panel="event-feed"
        state={state}
        loadingText="正在加载事件流…"
        emptyText={emptiness.text}
        onReload={reload}
      />
      {state.status === 'empty' ? (
        <p
          className="world-notice world-notice--info"
          data-testid="event-feed-empty-reason"
          data-reason={emptiness.kind}
        >
          {emptiness.detail}
        </p>
      ) : null}
      {place !== null && loaded.length > 0 && rows.length === 0 ? (
        <p className="world-notice world-notice--info" data-testid="event-place-filter-empty">
          已加载的 {loaded.length} 条事件里没有发生在这里的。这是筛选结果为空，不是事件流为空：
          翻页或清除筛选才能看到更多。
        </p>
      ) : null}
      {rows.length > 0 ? (
        <ol className="rows rows--feed" data-testid="event-feed-rows">
          {rows.map((event) => (
            <li className="rows__item" key={event.sequence} data-testid={`event-row-${event.sequence}`}>
              <div className="rows__head">
                <span className="rows__title" data-testid={`event-summary-${event.sequence}`}>
                  {event.summary}
                </span>
                <span className="badge" data-testid={`event-kind-${event.sequence}`}>
                  {event.kind}
                </span>
              </div>
              <p className="rows__meta">
                tick <span className="facts__u64">{event.tick}</span> · sequence{' '}
                <span className="facts__u64">{event.sequence}</span> · 主体{' '}
                <span className="facts__path" data-testid={`event-subject-${event.sequence}`}>
                  {event.subject_id}
                </span>{' '}
                · 地点{' '}
                <span
                  className="facts__path"
                  data-testid={`event-place-${event.sequence}`}
                  title={event.place_id ?? undefined}
                >
                  {event.place_id === null ? '与地点无关' : (event.place_name ?? event.place_id)}
                </span>
              </p>
            </li>
          ))}
        </ol>
      ) : null}
      <PanelPager panel="event-feed" state={state} onLoadMore={loadMore} />
    </section>
  );
}
