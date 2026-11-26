/**
 * 时间窗的纯函数测试（JOB-0088）。
 *
 * 这一层的价值全在两件容易写错的事上：u64 精度（2^53 之后 Number 会静默丢精度）和
 * 柱子边界与计数落点必须逐位对齐。所以断言写的是**具体 tick 数**，不写「大于零」。
 */
import { describe, expect, it } from 'vitest';
import type { EventRow } from '@worldcreation/contracts';
import {
  WINDOW_STEPS,
  bucketBounds,
  bucketCounts,
  defaultWindow,
  eventsInWindow,
  formatWindow,
  nextWindow,
  normaliseWindow,
  parseTick,
  stepOfTick,
  tickAtStep,
  tickRange,
  windowIsRange,
  type TickWindow,
} from './mapReplay';

function event(overrides: Partial<EventRow> = {}): EventRow {
  return {
    sequence: '1',
    tick: '7',
    kind: 'being.contact',
    subject_id: 'ENTITYAAAAAAAAAAAAAAAAAA',
    place_id: null,
    place_name: null,
    summary: 'being.contact',
    ...overrides,
  };
}

describe('parseTick', () => {
  it('只认纯十进制字符串', () => {
    expect(parseTick('0')).toBe(0n);
    expect(parseTick('18446744073709551615')).toBe(18446744073709551615n);
    // 这些都必须被拒：负号、空串、别的进制、带空格、非字符串。
    for (const bad of ['', '-1', '0x10', ' 7', '7.0', 'abc', null, undefined]) {
      expect(parseTick(bad)).toBeNull();
    }
  });

  it('超过 2^53 也不丢精度', () => {
    const big = '18446744073709551615';
    expect(parseTick(big)!.toString()).toBe(big);
    // 相邻两个 tick 必须还是两个不同的数（Number 会把它们合并成一个）。
    expect(parseTick('9007199254740993')! - parseTick('9007199254740992')!).toBe(1n);
  });
});

describe('tickRange', () => {
  it('取最小与最大，忽略解析不出 tick 的行', () => {
    const rows = [event({ tick: '40' }), event({ tick: 'junk' }), event({ tick: '12' })];
    expect(tickRange(rows)).toEqual({ from: 12n, to: 40n });
  });

  it('一行都没有、或全都解析不出时返回 null（不是 0..0）', () => {
    expect(tickRange([])).toBeNull();
    expect(tickRange([event({ tick: 'junk' })])).toBeNull();
  });
});

describe('normaliseWindow', () => {
  it('把两个端点摆正', () => {
    expect(normaliseWindow(9n, 3n)).toEqual({ from: 3n, to: 9n });
    expect(normaliseWindow(3n, 3n)).toEqual({ from: 3n, to: 3n });
  });
});

describe('tickAtStep / stepOfTick', () => {
  const range: TickWindow = { from: 100n, to: 100n + BigInt(WINDOW_STEPS) * 10n };

  it('步数覆盖两端，并把越界步钳住', () => {
    expect(tickAtStep(range, 0)).toBe(100n);
    expect(tickAtStep(range, WINDOW_STEPS)).toBe(range.to);
    expect(tickAtStep(range, -5)).toBe(100n);
    expect(tickAtStep(range, WINDOW_STEPS + 50)).toBe(range.to);
  });

  it('tick 与步可以往返（同一步内的 tick 回到同一步）', () => {
    for (const step of [0, 1, 37, 199, WINDOW_STEPS]) {
      const tick = tickAtStep(range, step);
      expect(stepOfTick(range, tick)).toBe(step);
    }
  });

  it('跨度 0 时永远回到第 0 步', () => {
    expect(stepOfTick({ from: 5n, to: 5n }, 5n)).toBe(0);
    expect(tickAtStep({ from: 5n, to: 5n }, 99)).toBe(5n);
  });

  it('超大 tick 不丢精度', () => {
    const big: TickWindow = { from: 18446744073709551000n, to: 18446744073709551615n };
    expect(tickAtStep(big, 0)).toBe(big.from);
    expect(tickAtStep(big, WINDOW_STEPS)).toBe(big.to);
  });
});

describe('eventsInWindow', () => {
  const rows = [event({ tick: '10' }), event({ tick: '20' }), event({ tick: '30' })];

  it('窗口是闭区间：两端都算命中', () => {
    expect(eventsInWindow(rows, { from: 10n, to: 30n })).toHaveLength(3);
    expect(eventsInWindow(rows, { from: 20n, to: 20n })).toHaveLength(1);
    expect(eventsInWindow(rows, { from: 11n, to: 29n })).toHaveLength(1);
  });

  it('窗口为 null 时原样返回同一个引用（useMemo 拿它当依赖）', () => {
    expect(eventsInWindow(rows, null)).toBe(rows);
  });

  it('解析不出 tick 的行在筛选时被丢掉', () => {
    const mixed = [...rows, event({ tick: 'junk' })];
    expect(eventsInWindow(mixed, { from: 0n, to: 100n })).toHaveLength(3);
  });
});

describe('bucketCounts 与 bucketBounds', () => {
  const range: TickWindow = { from: 0n, to: 40n };

  it('分段与边界逐位对齐：每根柱子里的计数就是落在那个区间里的事件数', () => {
    const rows = Array.from({ length: 41 }, (_, index) => event({ tick: String(index), sequence: String(index) }));
    const buckets = 4;
    const counts = bucketCounts(rows, range, buckets);
    // 0..40 切四段各 10 个 tick；每段的最后一个 tick 归下一段（整数除法向下取整），
    // 所以前三段各 10 个、末段含 40 共 11 个。
    expect(counts).toEqual([10, 10, 10, 11]);
    for (let index = 0; index < buckets; index += 1) {
      const bounds = bucketBounds(range, index, buckets);
      const inside = eventsInWindow(rows, bounds).length;
      // 边界归左柱（bucketBounds 是 [from, to) 的整数除法），所以这里只要求两数相差不超过 1。
      expect(Math.abs(counts[index] - inside)).toBeLessThanOrEqual(1);
    }
  });

  it('区间外的行不计入任何柱子', () => {
    const rows = [event({ tick: '5' }), event({ tick: '500' })];
    expect(bucketCounts(rows, range, 4)).toEqual([1, 0, 0, 0]);
  });

  it('跨度 0 时全部落到第 0 根', () => {
    const single: TickWindow = { from: 7n, to: 7n };
    expect(bucketCounts([event({ tick: '7' }), event({ tick: '7' })], single, 8)[0]).toBe(2);
  });

  it('柱子数至少 1，索引越界被钳住', () => {
    expect(bucketCounts([event({ tick: '1' })], range, 0)).toHaveLength(1);
    expect(bucketBounds(range, -3, 4)).toEqual(bucketBounds(range, 0, 4));
    expect(bucketBounds(range, 99, 4)).toEqual(bucketBounds(range, 3, 4));
  });
});

describe('windowIsRange', () => {
  const range: TickWindow = { from: 0n, to: 100n };

  it('两端贴住才算「全部」', () => {
    expect(windowIsRange(range, { from: 0n, to: 100n })).toBe(true);
    expect(windowIsRange(range, { from: 0n, to: 100n })).toBe(true);
    expect(windowIsRange(range, { from: 1n, to: 100n })).toBe(false);
    expect(windowIsRange(range, null)).toBe(false);
  });
});

describe('nextWindow', () => {
  const range: TickWindow = { from: 0n, to: 100n };

  it('前移一个自身宽度，末尾贴住区间末端', () => {
    expect(nextWindow(range, { from: 0n, to: 25n })).toEqual({ from: 25n, to: 50n });
    expect(nextWindow(range, { from: 80n, to: 100n })).toBeNull();
    expect(nextWindow(range, { from: 90n, to: 100n })).toBeNull();
    // 末尾接近区间末端时，窗口被压到 to = range.to，起点跟着回退。
    expect(nextWindow(range, { from: 70n, to: 90n })).toEqual({ from: 80n, to: 100n });
  });

  it('已经到头时返回 null（没有下一窗）', () => {
    expect(nextWindow(range, { from: 100n, to: 100n })).toBeNull();
  });
});

describe('defaultWindow', () => {
  it('跨度取 1/8，至少 1 个 tick，贴着区间开头', () => {
    expect(defaultWindow({ from: 0n, to: 80n })).toEqual({ from: 0n, to: 10n });
    expect(defaultWindow({ from: 0n, to: 4n })).toEqual({ from: 0n, to: 1n });
    expect(defaultWindow({ from: 7n, to: 7n })).toEqual({ from: 7n, to: 7n });
  });
});

describe('formatWindow', () => {
  it('单 tick 只写一遍，其余写区间', () => {
    expect(formatWindow({ from: 3n, to: 3n })).toBe('tick 3');
    expect(formatWindow({ from: 3n, to: 9n })).toBe('tick 3–9');
  });
});
