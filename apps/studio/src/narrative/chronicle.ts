/**
 * 编年史分组：把一次读取返回的散文行整理成“按 tick 分组的时间轴”。
 *
 * 为什么分组放在纯函数里而不是组件里：分组顺序是这一屏最容易读错的东西，
 * 值得单独测试。规则只有两条：
 *
 *   1. 组间按 `tick` **降序**——编年史先给最新的时刻，读者打开面板先看到“刚刚”；
 *   2. 组内按 `sequence` **升序**——同一 tick 内 sequence 是写入顺序，倒过来会
 *      让一段对话从后往前读。
 *
 * 不排序“看起来差不多”的行：`tick` 相等时按 sequence，sequence 相等时按输入顺序
 * （`Array.prototype.sort` 在 ES2019 之后是稳定排序，但这里显式比较，避免读者去查规范）。
 */
import type { NarrativeRow } from './client';

/** 一个 tick 的刻度及其下的散文。 */
export interface ChronicleGroup {
  readonly tick: number;
  readonly rows: readonly NarrativeRow[];
}

/**
 * 按 tick 分组，组间降序、组内升序。
 *
 * 传入的数组不会被就地修改：调用方仍在用 `batch.rows` 算计数。
 */
export function groupRowsByTick(rows: readonly NarrativeRow[]): readonly ChronicleGroup[] {
  const sorted = [...rows].sort((left, right) => {
    if (left.tick !== right.tick) {
      return left.tick > right.tick ? -1 : 1;
    }
    if (left.sequence !== right.sequence) {
      return left.sequence < right.sequence ? -1 : 1;
    }
    return 0;
  });

  const groups: { tick: number; rows: NarrativeRow[] }[] = [];
  for (const row of sorted) {
    const last = groups[groups.length - 1];
    if (last !== undefined && last.tick === row.tick) {
      last.rows.push(row);
    } else {
      groups.push({ tick: row.tick, rows: [row] });
    }
  }
  return groups;
}

/**
 * 一组行里最小的 sequence。
 *
 * 只用于界面上“本 tick 共 N 条，序号从 x 到 y”这样的刻度说明：
 * sequence 是旁路库自己的序号，不是世界事件编号，界面必须用数字说明这一点。
 */
export function sequenceRange(rows: readonly NarrativeRow[]): { readonly first: number; readonly last: number } | null {
  if (rows.length === 0) {
    return null;
  }
  let first = rows[0]!.sequence;
  let last = first;
  for (const row of rows) {
    if (row.sequence < first) {
      first = row.sequence;
    }
    if (row.sequence > last) {
      last = row.sequence;
    }
  }
  return { first, last };
}
