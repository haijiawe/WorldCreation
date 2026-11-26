/**
 * 世界页的「这句话到底是哪种状态」判定。
 *
 * 目的很具体：把三种看起来都是「空」的情况拆开，别让它们都塌成一句
 * 「加载中」，也别让用户把「世界真的没有生灵」当成「请求失败」。
 *
 * 1. `tick 仍为 0`：模拟还没推进过，投影里除初始数据外什么都没有 —— 正常；
 * 2. `世界没有任何生灵`：`being_count` 就是 0，这是世界的真实内容；
 * 3. `投影 revision 落后于 tick`：`Revision` 在每次成功提交一个 tick 或一个外部
 *    command 后单调递增（docs/05-domain-runtime-contracts.md），所以
 *    `revision < tick` 说明读到的这一行不是最新提交后的视图 —— 只读视图过期，
 *    不代表世界丢了 tick，也不代表世界损坏。
 *
 * 全部是纯函数：输入契约里的只读行，输出文案与判定；没有副作用，也不猜数据。
 */
import type { WorldOverviewRow } from '@worldcreation/contracts';

import { compareU64, isZeroU64 } from './format';

/**
 * 概览行的健康判定。
 *
 * - `tick-zero`：tick 为 0，世界还没推进；
 * - `revision-behind`：revision 小于 tick，投影落后；
 * - `fresh`：其余情况（revision ≥ tick 是正常的，command 也会推 revision）。
 */
export type ProjectionHealth =
  | { readonly kind: 'tick-zero'; readonly tick: string }
  | { readonly kind: 'revision-behind'; readonly tick: string; readonly revision: string }
  | { readonly kind: 'fresh'; readonly tick: string; readonly revision: string };

/** 判定一份概览行是否落后于它自己的 tick。 */
export function projectionHealth(row: WorldOverviewRow): ProjectionHealth {
  if (isZeroU64(row.tick)) {
    return { kind: 'tick-zero', tick: row.tick };
  }
  if (compareU64(row.revision, row.tick) < 0) {
    return { kind: 'revision-behind', tick: row.tick, revision: row.revision };
  }
  return { kind: 'fresh', tick: row.tick, revision: row.revision };
}

/**
 * 生灵列表为什么是空的。
 *
 * - `unknown`：概览还没就绪，无法判断是空世界还是没推进；
 * - `world-fresh`：tick 为 0，世界还没推进过；
 * - `no-beings`：`being_count` 为 0，世界确实没有生灵；
 * - `all-dead`：`being_count` > 0 但 `alive_count` 为 0，没有存活生灵；
 * - `page-empty`：概览说有生灵，这一页却拿到 0 行 —— 分页/筛选边界，可以再读一次。
 */
export type BeingEmptyKind = 'unknown' | 'world-fresh' | 'no-beings' | 'all-dead' | 'page-empty';

export interface BeingEmptyCopy {
  readonly kind: BeingEmptyKind;
  /** `PanelStatus` 的空态主文案。 */
  readonly text: string;
  /** 这条空态的原因说明：为什么空，以及它不是哪种情况。 */
  readonly detail: string;
}

/** 依据概览行推出生灵空态文案；`row` 为 null 表示概览尚未就绪。 */
export function beingEmptyCopy(row: WorldOverviewRow | null): BeingEmptyCopy {
  if (row === null) {
    return {
      kind: 'unknown',
      text: '生灵列表为空：being_list 返回了 0 行。',
      detail:
        '概览还没有就绪，因此现在无法判断这是「世界本来就没有生灵」还是「世界还没开始推进」。等概览加载完成后这一页会给出确定说法。',
    };
  }
  if (isZeroU64(row.tick)) {
    return {
      kind: 'world-fresh',
      text: '生灵列表为空：这个世界还没有生灵（being_list 返回了 0 行）。',
      detail:
        'tick 仍为 0：模拟还没有推进过任何 tick，所以投影里除创建时的初始数据之外还不会有生灵。这不是加载失败，也不是筛选把行藏起来了。',
    };
  }
  if (row.being_count === 0) {
    return {
      kind: 'no-beings',
      text: '生灵列表为空：这个世界没有任何生灵（being_count = 0）。',
      detail: `tick 已经推进到 ${row.tick}，但世界的生灵总数为 0：这是这个世界的真实内容，不是查询失败。`,
    };
  }
  if (row.alive_count === 0) {
    return {
      kind: 'all-dead',
      text: '生灵列表为空：没有可展示的生灵行。',
      detail: `概览显示共 ${row.being_count} 个生灵、${row.alive_count} 个存活，全部已死亡；已死亡的行仍会以「已死亡」徽章出现在列表里，所以这一页确实拿到了 0 行。`,
    };
  }
  return {
    kind: 'page-empty',
    text: '生灵列表为空：being_list 这一页返回了 0 行。',
    detail: `概览显示共 ${row.being_count} 个生灵、${row.alive_count} 个存活，但这一页没有行：可能是分页边界，点「重新加载」再读一次。`,
  };
}

/**
 * 事件流为什么是空的。
 *
 * 与 `beingEmptyCopy` 同形，理由也相同：三种「空」必须分开说，否则读者会把
 * 「世界还没推进」当成「后端坏了」。
 *
 * 与生灵列表的一个真实差别：`world_overview` **没有**事件条数字段（见
 * `packages/contracts` 的 `WorldOverviewRow`），所以这里无法像生灵那样给出
 * 「总数为 0」的确定结论，只能说清已知的那部分——不猜一个总数出来。
 *
 * - `unknown`：概览还没就绪，判断不了；
 * - `world-fresh`：tick 为 0，世界还没推进过；
 * - `page-empty`：tick 已经推进，但这一页拿到 0 行；总数未知，可能是这段窗口
 *   没有事件，也可能是分页边界。
 */
export type EventEmptyKind = 'unknown' | 'world-fresh' | 'page-empty';

export interface EventEmptyCopy {
  readonly kind: EventEmptyKind;
  /** `PanelStatus` 的空态主文案。 */
  readonly text: string;
  /** 这条空态的原因说明：为什么空，以及它排除了哪种情况。 */
  readonly detail: string;
}

/** 依据概览行推出事件流空态文案；`row` 为 null 表示概览尚未就绪。 */
export function eventEmptyCopy(row: WorldOverviewRow | null): EventEmptyCopy {
  if (row === null) {
    return {
      kind: 'unknown',
      text: '事件流为空：event_feed 返回了 0 行。',
      detail:
        '概览还没有就绪，因此现在无法判断这是「世界还没有提交过任何事件」还是「世界还没开始推进」。等概览加载完成后这一页会给出确定说法。',
    };
  }
  if (isZeroU64(row.tick)) {
    return {
      kind: 'world-fresh',
      text: '事件流为空：这个世界还没有提交过事件（event_feed 返回了 0 行）。',
      detail:
        'tick 仍为 0：模拟还没有推进过任何 tick，事件是 tick 提交的产物，所以此刻事件流本来就是空的。这不是加载失败。',
    };
  }
  return {
    kind: 'page-empty',
    text: '事件流为空：event_feed 这一页返回了 0 行。',
    detail: `世界已经推进到 tick ${row.tick}，但这一页没有事件行：概览不提供事件总数，所以无法断定是世界从未产生事件，还是这一页落在分页边界上。点「重新加载」再读一次。`,
  };
}
