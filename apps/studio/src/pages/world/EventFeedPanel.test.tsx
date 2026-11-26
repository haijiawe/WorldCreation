/**
 * 事件流的地点筛选测试（JOB-0088）。
 *
 * 这条功能全靠一句话站得住：筛选只作用于**已加载**的行。所以界面必须同时写出
 * 「命中 X / 已加载 Y」，并且在筛完为空时说清「是筛完为空，不是事件流为空」——
 * 否则读者会以为那段时间世界没发生过事。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { EventRow } from '@worldcreation/contracts';

import type { PanelState } from '../useProjectionPanel';
import type { EventPlaceFilter } from './eventPlace';
import { EventFeedPanel } from './EventFeedPanel';

const HERE = 'LOCATIONAAAAAAAAAAAAAAAAAA';
const ELSEWHERE = 'LOCATIONBBBBBBBBBBBBBBBBBB';

function event(sequence: string, place: string | null): EventRow {
  return {
    sequence,
    tick: '10',
    kind: 'being.contact',
    subject_id: 'ENTITYAAAAAAAAAAAAAAAAAA',
    place_id: place,
    place_name: place === null ? null : '渡口',
    summary: `事件 ${sequence}`,
  };
}

function ready(rows: EventRow[]): PanelState<EventRow> {
  return { status: 'ready', rows } as unknown as PanelState<EventRow>;
}

const ROWS = [event('5', HERE), event('4', ELSEWHERE), event('3', null), event('2', HERE)];
const FILTER: EventPlaceFilter = { ids: [HERE], label: '渡口' };

describe('EventFeedPanel / 地点筛选', () => {
  it('没有筛选时不画筛选条', () => {
    render(<EventFeedPanel state={ready(ROWS)} reload={vi.fn()} loadMore={vi.fn()} />);

    expect(screen.queryByTestId('event-place-filter')).toBeNull();
    expect(screen.getAllByTestId(/^event-row-/)).toHaveLength(4);
  });

  it('筛选条同时写命中与已加载两个数，并列出只留下的行', () => {
    render(
      <EventFeedPanel state={ready(ROWS)} reload={vi.fn()} loadMore={vi.fn()} place={FILTER} />,
    );

    expect(screen.getByTestId('event-place-filter-label').textContent).toBe('渡口');
    expect(screen.getByTestId('event-place-filter-count').textContent).toBe('命中 2 / 已加载 4');
    expect(screen.getAllByTestId(/^event-row-/).map((row) => row.getAttribute('data-testid'))).toEqual([
      'event-row-5',
      'event-row-2',
    ]);
  });

  it('与地点无关的事件被筛掉（它不属于任何地点）', () => {
    render(
      <EventFeedPanel state={ready(ROWS)} reload={vi.fn()} loadMore={vi.fn()} place={FILTER} />,
    );

    expect(screen.queryByTestId('event-row-3')).toBeNull();
    expect(screen.queryByTestId('event-row-4')).toBeNull();
  });

  it('「清除筛选」把请求交回调用方', () => {
    const onClearPlace = vi.fn();
    render(
      <EventFeedPanel
        state={ready(ROWS)}
        reload={vi.fn()}
        loadMore={vi.fn()}
        place={FILTER}
        onClearPlace={onClearPlace}
      />,
    );

    fireEvent.click(screen.getByTestId('event-place-filter-clear'));
    expect(onClearPlace).toHaveBeenCalledTimes(1);
  });

  it('筛完为空时说明是筛选结果为空，不是事件流为空', () => {
    render(
      <EventFeedPanel
        state={ready([event('1', ELSEWHERE)])}
        reload={vi.fn()}
        loadMore={vi.fn()}
        place={FILTER}
      />,
    );

    const hint = screen.getByTestId('event-place-filter-empty');
    expect(hint.textContent).toContain('不是事件流为空');
    expect(screen.queryByTestId('event-feed-rows')).toBeNull();
  });

  it('命中为零时不画「事件流为空」那段（那是另一种空）', () => {
    render(
      <EventFeedPanel
        state={ready([event('1', ELSEWHERE)])}
        reload={vi.fn()}
        loadMore={vi.fn()}
        place={FILTER}
      />,
    );

    // 已加载 1 条，所以状态是 ready 而不是 empty：不该出现「事件流为空」的解释。
    expect(screen.queryByTestId('event-feed-empty-reason')).toBeNull();
  });
});
