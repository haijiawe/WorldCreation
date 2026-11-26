/**
 * 每层顶部的一句话摘要。
 *
 * 摘要只用这一层真实存在的计数拼出来：没有计数就没有那句话的一部分，也不会
 * 出现“若干”“多条”这类编造的量词。计数为 0 时照样如实写 0——那正是玩家想知道
 * 的事，而不是需要粉饰的事。
 */
import type { ReactNode } from 'react';

import './layers.css';

/**
 * 六层的稳定名字，和 testid 的后缀一致。
 *
 * 这里没有从 `./client` 导入 `LayerName`（那边才是有线名字的权威来源），因为
 * `client.ts` 顶层 import 了 `@tauri-apps/api/core`；摘要与空层块是纯展示件，
 * 不该为了一个字符串联合把 Tauri 绑进来。两边一旦漂移也不会静默：`LayerViewPanel`
 * 把 client 的 `LayerName` 传进来时（或新增一层时漏传）就是类型错。
 */
export type LayerName =
  | 'politics'
  | 'military'
  | 'exploration'
  | 'stage'
  | 'industry'
  | 'culture';

export interface LayerSummaryProps {
  readonly layer: LayerName;
  readonly children: ReactNode;
}

export function LayerSummary({ layer, children }: LayerSummaryProps) {
  return (
    <p className="layer-summary" data-testid={`layer-${layer}-summary`}>
      {children}
    </p>
  );
}

/**
 * 一组行记录里最大的 `day`；没有一天也读不出来时返回 null。
 *
 * 只认 `number` 类型的 day：wire 上缺字段时是 `null`，缺字段不等于第 0 天，
 * 所以这里不把 null 当成 0 参与比较。
 */
export function latestDay(rows: readonly unknown[]): number | null {
  let latest: number | null = null;
  for (const row of rows) {
    if (typeof row !== 'object' || row === null) {
      continue;
    }
    const day = (row as { day?: unknown }).day;
    if (typeof day !== 'number' || !Number.isFinite(day)) {
      continue;
    }
    if (latest === null || day > latest) {
      latest = day;
    }
  }
  return latest;
}

/**
 * 摘要尾巴：“，最近一条记在第 N 天”。读不出任何一天时返回空串，于是那句话
 * 就自然结束，不会留下“第 未测量 天”这种假日期。
 */
export function latestDayPhrase(rows: readonly unknown[]): string {
  const day = latestDay(rows);
  return day === null ? '' : `，最近一条记在第 ${day} 天`;
}
