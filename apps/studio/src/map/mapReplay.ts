/**
 * 时间窗：地图只画「窗口内」的事件。
 *
 * ## 为什么全是 BigInt
 *
 * `tick` 在契约里是 u64 的十进制字符串（`EventRow.tick`、`WorldSummary.tick`）。
 * 超过 2^53 之后 `Number` 会静默丢精度——两个相邻 tick 会变成同一个数，窗口边界
 * 就会把事件算到隔壁去。所以这里从解析到比较、到插值，一律 `BigInt`；只有落到
 * 界面文字时才 `toString()`。
 *
 * ## 为什么用「步」而不是直接拖 tick
 *
 * `<input type="range">` 的值是浮点数，跨度 10^18 的刻度放不进它。所以滑块走
 * `0..WINDOW_STEPS` 的归一化步，步到 tick 的换算在 BigInt 里做：整个跨度被切成
 * `WINDOW_STEPS` 段，第 n 步正好是 `from + span * n / steps`（整数除法，向下取整）。
 * 这样即使跨 10^18 也不会有一格重复或跳跃，代价是拖动粒度是「跨度的 1/200」，
 * 界面上把两个端点的 tick 原样写出来，读者看得见自己停在哪。
 *
 * ## 筛选是「已加载的事件」
 *
 * `event_feed` 按 `(tick desc, sequence desc)` 游标分页，没有范围查询。这里筛的
 * 只是容器已经读回来的那些行，所以调用方必须把「已加载」与「命中」两个数字都写在
 * 界面上——不能让人以为窗口外的世界没发生过事。
 */
import type { EventRow } from '@worldcreation/contracts';

/** 一个闭区间时间窗；`from` 与 `to` 都含在窗内。 */
export interface TickWindow {
  readonly from: bigint;
  readonly to: bigint;
}

/** 滑块的归一化步数。200 段在 1440px 宽下大约每段 6px。 */
export const WINDOW_STEPS = 200;

const DECIMAL = /^\d+$/;

/** 只认纯十进制 u64 字符串；空串、负号、别的进制、非字符串都算解析失败。 */
export function parseTick(value: string | null | undefined): bigint | null {
  if (typeof value !== 'string' || !DECIMAL.test(value)) {
    return null;
  }
  try {
    return BigInt(value);
  } catch {
    return null;
  }
}

/**
 * 已加载事件覆盖的 tick 区间（最小..最大）。
 *
 * 一行都解析不出 tick 时返回 `null`——那不是「窗口是 0..0」，是「没有可回放的东西」。
 */
export function tickRange(events: readonly EventRow[]): TickWindow | null {
  let min: bigint | null = null;
  let max: bigint | null = null;
  for (const event of events) {
    const tick = parseTick(event.tick);
    if (tick === null) {
      continue;
    }
    if (min === null || tick < min) {
      min = tick;
    }
    if (max === null || tick > max) {
      max = tick;
    }
  }
  return min === null || max === null ? null : { from: min, to: max };
}

/** 把两个端点摆正：`from` 必须不大于 `to`。 */
export function normaliseWindow(a: bigint, b: bigint): TickWindow {
  return a <= b ? { from: a, to: b } : { from: b, to: a };
}

/** 归一化步 → tick。步会被钳进 `0..steps`。 */
export function tickAtStep(range: TickWindow, step: number, steps = WINDOW_STEPS): bigint {
  const safeSteps = steps > 0 ? steps : 1;
  const clamped = Math.min(Math.max(Math.trunc(step), 0), safeSteps);
  const span = range.to - range.from;
  return range.from + (span * BigInt(clamped)) / BigInt(safeSteps);
}

/**
 * tick → 最近的归一化步（四舍五入到最近的步边界）。
 *
 * 用来把「外部传进来的窗口」翻译成滑块位置；窗口端点在步与步之间时，取最近的一步，
 * 免得滑块显示的刻度与实际窗口差一格。
 */
export function stepOfTick(range: TickWindow, tick: bigint, steps = WINDOW_STEPS): number {
  const safeSteps = steps > 0 ? steps : 1;
  const span = range.to - range.from;
  if (span === 0n) {
    return 0;
  }
  const clamped = tick < range.from ? range.from : tick > range.to ? range.to : tick;
  const scaled = ((clamped - range.from) * BigInt(safeSteps) + span / 2n) / span;
  return Number(scaled);
}

/**
 * 筛出窗口内的事件。
 *
 * `window === null` 表示「不筛」，此时**原样返回同一个引用**：几处 `useMemo` 拿它
 * 当依赖，每次渲染新造空数组就是白算一遍。
 */
export function eventsInWindow(
  events: readonly EventRow[],
  window: TickWindow | null,
): readonly EventRow[] {
  if (window === null) {
    return events;
  }
  return events.filter((event) => {
    const tick = parseTick(event.tick);
    return tick !== null && tick >= window.from && tick <= window.to;
  });
}

/**
 * 直方图：把区间切成 `buckets` 段，数每段里有多少事件。
 *
 * 分段与 `tickAtStep` 用同一套整数除法，所以柱子与滑块刻度是对齐的：把窗口拖到
 * 某几根柱子上，命中的就是那几根柱子里的事件。跨度 0（只有一个 tick）时全部落到
 * 第 0 根。
 */
export function bucketCounts(
  events: readonly EventRow[],
  range: TickWindow,
  buckets: number,
): number[] {
  const count = Math.max(1, Math.trunc(buckets));
  const counts = new Array<number>(count).fill(0);
  const span = range.to - range.from;
  for (const event of events) {
    const tick = parseTick(event.tick);
    if (tick === null || tick < range.from || tick > range.to) {
      continue;
    }
    const index = span === 0n ? 0 : Number(((tick - range.from) * BigInt(count)) / span);
    counts[Math.min(index, count - 1)] += 1;
  }
  return counts;
}

/**
 * 第 `index` 根柱子覆盖的 tick 区间，与 `bucketCounts` 的分段**逐位对齐**。
 *
 * 必须共用同一套整数除法：柱子用浮点算边界、计数用 BigInt 算落点，两者会在边界上
 * 差一格，于是「拖到柱子上」与「柱子里的事件」对不上。
 */
export function bucketBounds(
  range: TickWindow,
  index: number,
  buckets: number,
): TickWindow {
  const count = Math.max(1, Math.trunc(buckets));
  const slot = Math.min(Math.max(Math.trunc(index), 0), count - 1);
  const span = range.to - range.from;
  const from = range.from + (span * BigInt(slot)) / BigInt(count);
  const to = range.from + (span * BigInt(slot + 1)) / BigInt(count);
  return { from, to };
}

/** 窗口是不是「全部」：端点正好贴着已加载区间的两端。 */
export function windowIsRange(range: TickWindow, window: TickWindow | null): boolean {
  return window !== null && window.from <= range.from && window.to >= range.to;
}

/**
 * 回放下一窗：把窗口整体前移一个自身的宽度，末尾贴着区间末端时返回 `null`（到头了）。
 *
 * 宽度从窗口自身算，所以拖窄之后回放也变细，不需要第二个参数去猜意图。
 */
export function nextWindow(range: TickWindow, window: TickWindow): TickWindow | null {
  const width = window.to - window.from;
  if (window.to >= range.to) {
    return null;
  }
  const step = width > 0n ? width : 1n;
  const to = window.to + step > range.to ? range.to : window.to + step;
  const from = to - width;
  return { from: from < range.from ? range.from : from, to };
}

/** 默认窗口：区间跨度的 1/8（至少 1 个 tick），贴着区间开头。 */
export function defaultWindow(range: TickWindow): TickWindow {
  const span = range.to - range.from;
  const width = span / 8n > 0n ? span / 8n : 1n;
  const to = range.from + width > range.to ? range.to : range.from + width;
  return { from: range.from, to };
}

/** 界面文字用：`tick 120–480`；一个 tick 时只写一遍。 */
export function formatWindow(window: TickWindow): string {
  return window.from === window.to
    ? `tick ${window.from.toString()}`
    : `tick ${window.from.toString()}–${window.to.toString()}`;
}
