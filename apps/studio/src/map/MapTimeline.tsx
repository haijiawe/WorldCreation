/**
 * 时间窗：在地图上按 tick 段筛事件。
 *
 * ## 它做的是「筛」，不是「回到过去」
 *
 * 地理层（区域、地点）与 `being_list` 读的都是**当前**状态，没有历史快照。所以这里
 * 拖时间窗，变的是「地图上归属哪些事件、各区活跃度算多少」，**不会**把地形、人口、
 * 市场拖回当时的模样——那需要服务端存历史，现在没有。界面必须把这句写在控件旁边，
 * 否则读者会把它当成时间机器。
 *
 * ## 为什么是两根滑块而不是一个窗口
 *
 * 一根滑块只能表示「一个点」，要表达「从哪到哪」就得有第二个端点。两根原生
 * `range` 各有 label，键盘左右箭头就能调，比自绘拖拽省掉一整套指针逻辑。
 * 归一化步与 tick 的换算在 `mapReplay` 里，全 BigInt。
 *
 * ## 回放与减少动效
 *
 * 「播放」只是把窗口按自身宽度一格一格往前挪，靠 `setInterval`。系统开了
 * `prefers-reduced-motion: reduce` 时不给自动播放，只留手动拖动——自动位移正是这条
 * 设置要挡的东西。
 */
import { useEffect, useMemo, useRef, useState } from 'react';

import type { EventRow } from '@worldcreation/contracts';

import { useMediaQuery } from '../theme';
import {
  WINDOW_STEPS,
  bucketBounds,
  bucketCounts,
  defaultWindow,
  eventsInWindow,
  formatWindow,
  nextWindow,
  normaliseWindow,
  stepOfTick,
  tickAtStep,
  tickRange,
  type TickWindow,
} from './mapReplay';

/** 直方图柱数。32 根在 1440px 下每根十几个像素，够看出疏密。 */
const BUCKETS = 32;
/** 回放节拍。420ms 比一帧慢得多，读完一格的数字再动。 */
const PLAY_INTERVAL_MS = 420;
const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';

export interface MapTimelineProps {
  /** 容器已加载的事件（时间窗只在这一批里筛）。 */
  readonly events: readonly EventRow[];
  /** 当前窗口；`null` 表示不筛。 */
  readonly window: TickWindow | null;
  readonly onChange: (window: TickWindow | null) => void;
}

export function MapTimeline({ events, window, onChange }: MapTimelineProps) {
  const range = useMemo(() => tickRange(events), [events]);
  const counts = useMemo(
    () => (range === null ? [] : bucketCounts(events, range, BUCKETS)),
    [events, range],
  );
  const peak = useMemo(() => counts.reduce((top, count) => Math.max(top, count), 0), [counts]);
  const matched = useMemo(() => eventsInWindow(events, window).length, [events, window]);

  const reducedMotion = useMediaQuery(REDUCED_MOTION_QUERY, false);
  const [playing, setPlaying] = useState(false);

  /*
   * 回放的每一格都要从「最新的窗口」往前推，但 `setInterval` 的回调闭包只认建立
   * 那一刻的 props。用 ref 拿最新值，间隔本身不因为窗口变化而重建——重建会让
   * 每 420ms 的节拍变成「拖一下重来一次」的抖动。
   */
  const latest = useRef<{ readonly range: TickWindow; readonly window: TickWindow | null } | null>(
    null,
  );
  latest.current = range === null ? null : { range, window };

  useEffect(() => {
    if (!playing) {
      return undefined;
    }
    const timer = setInterval(() => {
      const current = latest.current;
      if (current === null) {
        setPlaying(false);
        return;
      }
      const next = nextWindow(current.range, current.window ?? defaultWindow(current.range));
      if (next === null) {
        setPlaying(false);
        return;
      }
      onChange(next);
    }, PLAY_INTERVAL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [playing, onChange]);

  // 窗口被外部清掉或事件重读之后，播放就该停：继续播会从一个已经被丢掉的位置接着走。
  useEffect(() => {
    if (playing && window === null) {
      setPlaying(false);
    }
  }, [playing, window]);

  if (range === null) {
    return (
      <p className="map-timeline__none" data-testid="map-timeline-unavailable">
        已加载的事件里没有可解析的 tick，时间窗用不了。
      </p>
    );
  }

  const singleTick = range.from === range.to;
  const fromStep = window === null ? 0 : stepOfTick(range, window.from);
  const toStep = window === null ? WINDOW_STEPS : stepOfTick(range, window.to);
  const atEnd = window !== null && window.to >= range.to;

  const setFrom = (step: number) => {
    const from = tickAtStep(range, step);
    const to = window === null ? range.to : window.to;
    onChange(normaliseWindow(from, to < from ? from : to));
  };
  const setTo = (step: number) => {
    const to = tickAtStep(range, step);
    const from = window === null ? range.from : window.from;
    onChange(normaliseWindow(from > to ? to : from, to));
  };

  return (
    <section className="map-timeline" data-testid="map-timeline" aria-label="事件时间窗">
      <div className="map-timeline__head">
        <p className="map-timeline__title">时间窗</p>
        <p className="map-timeline__readout" data-testid="map-timeline-readout">
          {window === null ? '全部时间' : formatWindow(window)}
          {' · '}命中 <strong data-testid="map-timeline-matched">{matched}</strong> / 已加载{' '}
          <strong data-testid="map-timeline-loaded">{events.length}</strong> 条
        </p>
      </div>

      <div className="map-timeline__bars" data-testid="map-timeline-bars" aria-hidden="true">
        {counts.map((count, index) => {
          const bucket = bucketBounds(range, index, BUCKETS);
          const inWindow = window !== null && bucket.to >= window.from && bucket.from <= window.to;
          const height = peak === 0 ? 0 : Math.round((count / peak) * 100);
          // 0 条的桶不画柱子：留一根 2px 的短横会被读成「这一格有事件」。
          const empty = count === 0 ? ' map-timeline__bar--empty' : '';
          return (
            <span
              key={index}
              className={`map-timeline__bar${empty}${inWindow ? ' map-timeline__bar--hit' : ''}`}
              data-testid={`map-timeline-bar-${index}`}
              data-count={count}
              data-hit={inWindow ? 'true' : 'false'}
              style={{ height: `${height}%` }}
            />
          );
        })}
      </div>

      <div className="map-timeline__sliders">
        <label className="map-timeline__slider">
          <span>窗口起点</span>
          <input
            type="range"
            min={0}
            max={WINDOW_STEPS}
            step={1}
            value={fromStep}
            disabled={singleTick}
            data-testid="map-timeline-from"
            onChange={(event) => {
              setFrom(Number(event.target.value));
            }}
          />
        </label>
        <label className="map-timeline__slider">
          <span>窗口终点</span>
          <input
            type="range"
            min={0}
            max={WINDOW_STEPS}
            step={1}
            value={toStep}
            disabled={singleTick}
            data-testid="map-timeline-to"
            onChange={(event) => {
              setTo(Number(event.target.value));
            }}
          />
        </label>
      </div>

      <div className="map-timeline__actions">
        <button
          type="button"
          className="button button--small"
          data-testid="map-timeline-play"
          aria-pressed={playing}
          disabled={reducedMotion || singleTick || (playing ? false : atEnd)}
          onClick={() => {
            if (!playing && window === null) {
              onChange(defaultWindow(range));
            }
            setPlaying((current) => !current);
          }}
        >
          {playing ? '暂停' : '播放'}
        </button>
        <button
          type="button"
          className="button button--small"
          data-testid="map-timeline-reset"
          disabled={window === null}
          onClick={() => {
            setPlaying(false);
            onChange(null);
          }}
        >
          全部时间
        </button>
        {reducedMotion ? (
          <span className="map-timeline__motion" data-testid="map-timeline-motion">
            系统要求减少动效，自动回放已关闭；拖动滑块即可。
          </span>
        ) : null}
      </div>

      <p className="map-timeline__note">
        时间窗只筛<strong>已加载</strong>的 {events.length} 条事件；地图与人口读的是
        <strong>现在</strong>的快照，不会回到当时的模样。
      </p>
    </section>
  );
}
