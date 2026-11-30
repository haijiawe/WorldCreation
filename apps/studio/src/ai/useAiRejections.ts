/**
 * 「最近被拒绝的 proposal」子列表的面板局部状态。
 *
 * 刻意与 `useAiPanel` 分开：这些拒绝行来自
 * 已有的 `event_feed` 投影，而不是 `ai_status`，并且读取失败
 * 只应让这个列表降级——绝不能影响 AI 面板自身的状态，也绝不能影响
 * 世界页面的三个投影面板。因此它的三种状态是
 * AI 面板内部的子状态，而不是第二份五状态契约。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import type { AiRejectionSource, RejectedProposal } from './rejections';

export type RejectionState =
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly items: readonly RejectedProposal[] }
  | { readonly status: 'error'; readonly failure: ProjectionFailure };

export interface RejectionFeed {
  readonly state: RejectionState;
  readonly reload: () => void;
}

/**
 * 每个 `(source, limit)` 组合最多读取一次最新的拒绝行。
 *
 * `null` 源表示「尚未接线」（调用方还没选中任何世界，也没有
 * 传入 feed）：那是空列表，不是错误——这里没有东西要
 * degrade.
 */
export function useAiRejections(
  source: AiRejectionSource | null,
  limit = 5,
): RejectionFeed {
  const [state, setState] = useState<RejectionState>({ status: 'loading' });
  const tokenRef = useRef(0);

  const run = useCallback(async (): Promise<void> => {
    const token = tokenRef.current + 1;
    tokenRef.current = token;

    if (source === null) {
      setState({ status: 'ready', items: [] });
      return;
    }

    setState({ status: 'loading' });
    let items: readonly RejectedProposal[];
    try {
      items = await source.recentRejections(limit);
    } catch (error: unknown) {
      if (tokenRef.current !== token) {
        return;
      }
      setState({ status: 'error', failure: explainProjectionError(error) });
      return;
    }

    if (tokenRef.current !== token) {
      return;
    }
    setState({ status: 'ready', items });
  }, [limit, source]);

  useEffect(() => {
    void run();
    return () => {
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run();
  }, [run]);

  return { state, reload };
}