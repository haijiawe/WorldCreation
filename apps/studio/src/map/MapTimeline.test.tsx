/**
 * 时间窗控件测试（JOB-0088）。
 *
 * 钉住的是三条容易做错的事：①读数必须同时写「命中 / 已加载」（只写命中会让人以为
 * 那就是全量）；②系统要求减少动效时不给自动播放，只留手动拖动；③回放到末尾就停，
 * 不会绕回开头。
 */
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import type { EventRow } from '@worldcreation/contracts';

import { MapTimeline } from './MapTimeline';
import type { TickWindow } from './mapReplay';

function event(tick: string, sequence = tick): EventRow {
  return {
    sequence,
    tick,
    kind: 'being.contact',
    subject_id: 'ENTITYAAAAAAAAAAAAAAAAAA',
    place_id: null,
    place_name: null,
    summary: 'being.contact',
  };
}

/** 0..40 五个 tick，够摆出一段可见的分布。 */
const EVENTS = ['0', '10', '20', '30', '40'].map((tick) => event(tick));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function stubReducedMotion(matches: boolean): void {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => ({
      matches: query === '(prefers-reduced-motion: reduce)' ? matches : false,
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  );
}

/**
 * 有状态的宿主：播放必须把新窗口喂回去，否则组件里「窗口被清掉就停播」那条守卫会
 * 立刻把刚点开的播放关掉——真实调用方就是这么写的（`onChange` 就是 setState）。
 */
function Harness({ events }: { readonly events: readonly EventRow[] }) {
  const [window, setWindow] = useState<TickWindow | null>(null);
  return <MapTimeline events={events} window={window} onChange={setWindow} />;
}

describe('MapTimeline', () => {
  it('未筛时读数是「全部时间」，命中数等于已加载数', () => {
    render(<MapTimeline events={EVENTS} window={null} onChange={() => {}} />);

    expect(screen.getByTestId('map-timeline-readout').textContent).toContain('全部时间');
    expect(screen.getByTestId('map-timeline-matched').textContent).toBe('5');
    expect(screen.getByTestId('map-timeline-loaded').textContent).toBe('5');
  });

  it('直方图每根柱子带自己的计数', () => {
    render(<MapTimeline events={EVENTS} window={null} onChange={() => {}} />);

    const counts = screen
      .getAllByTestId(/^map-timeline-bar-/)
      .map((bar) => Number(bar.getAttribute('data-count')));
    // 32 根柱子的计数之和必须等于已加载的行数：一根都不许丢。
    expect(counts.reduce((sum, count) => sum + count, 0)).toBe(EVENTS.length);
  });

  it('窗口生效时命中数变少，读数写出窗口两端', () => {
    const window: TickWindow = { from: 10n, to: 30n };
    render(<MapTimeline events={EVENTS} window={window} onChange={() => {}} />);

    expect(screen.getByTestId('map-timeline-readout').textContent).toContain('tick 10–30');
    expect(screen.getByTestId('map-timeline-matched').textContent).toBe('3');
    expect(screen.getByTestId('map-timeline-loaded').textContent).toBe('5');
  });

  it('拖起点滑块把窗口收窄', () => {
    const onChange = vi.fn();
    render(<MapTimeline events={EVENTS} window={{ from: 0n, to: 40n }} onChange={onChange} />);

    fireEvent.change(screen.getByTestId('map-timeline-from'), { target: { value: '100' } });

    expect(onChange).toHaveBeenCalledTimes(1);
    const next = onChange.mock.calls[0][0] as TickWindow;
    // 起点落在中间某处，终点不动。
    expect(next.to).toBe(40n);
    expect(next.from).toBeGreaterThan(0n);
    expect(next.from).toBeLessThan(40n);
  });

  it('拖终点滑块不会越过起点（两端被摆正）', () => {
    const onChange = vi.fn();
    render(<MapTimeline events={EVENTS} window={{ from: 30n, to: 40n }} onChange={onChange} />);

    fireEvent.change(screen.getByTestId('map-timeline-to'), { target: { value: '0' } });

    const next = onChange.mock.calls[0][0] as TickWindow;
    expect(next.from).toBeLessThanOrEqual(next.to);
  });

  it('未筛时「全部时间」按钮是禁用的；点了之后清空窗口', () => {
    const onChange = vi.fn();
    const { rerender } = render(<MapTimeline events={EVENTS} window={null} onChange={onChange} />);
    expect((screen.getByTestId('map-timeline-reset') as HTMLButtonElement).disabled).toBe(true);

    rerender(<MapTimeline events={EVENTS} window={{ from: 0n, to: 10n }} onChange={onChange} />);
    fireEvent.click(screen.getByTestId('map-timeline-reset'));
    expect(onChange).toHaveBeenCalledWith(null);
  });

  it('播放从头开窗，一格一格往前推，到末尾自己停', () => {
    // 只假造定时器：React 自己的调度也用 setTimeout，整套假掉会把状态更新挂住。
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    render(<Harness events={EVENTS} />);

    fireEvent.click(screen.getByTestId('map-timeline-play'));
    expect(screen.getByTestId('map-timeline-play').textContent).toBe('暂停');
    // 默认窗口贴着区间开头，宽度是跨度的 1/8（0..40 → 0..5）。
    expect(screen.getByTestId('map-timeline-readout').textContent).toContain('tick 0–5');

    // 一格 5 个 tick，8 格到末尾；多给几拍，确认它自己停下而不是绕回开头。
    for (let step = 0; step < 20; step += 1) {
      act(() => {
        vi.advanceTimersByTime(420);
      });
    }

    expect(screen.getByTestId('map-timeline-readout').textContent).toContain('tick 35–40');
    expect(screen.getByTestId('map-timeline-play').textContent).toBe('播放');
    // 到头之后没有下一窗，按钮也就没有下一步可走。
    expect((screen.getByTestId('map-timeline-play') as HTMLButtonElement).disabled).toBe(true);
  });

  it('系统要求减少动效时不自动播放，并说明原因', () => {
    stubReducedMotion(true);
    render(<MapTimeline events={EVENTS} window={null} onChange={() => {}} />);

    expect((screen.getByTestId('map-timeline-play') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId('map-timeline-motion').textContent).toContain('减少动效');
  });

  it('没有可解析的 tick 时降级成一句说明，不画控件', () => {
    render(<MapTimeline events={[event('junk')]} window={null} onChange={() => {}} />);

    expect(screen.getByTestId('map-timeline-unavailable')).toBeTruthy();
    expect(screen.queryByTestId('map-timeline-bars')).toBeNull();
  });
});
