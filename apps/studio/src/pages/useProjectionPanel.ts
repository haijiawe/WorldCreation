/**
 * 单个世界面板的页面级局部投影状态。
 *
 * 重要：此 hook **不是** 世界状态存储。它只持有
 * 为当前面板取回的各页的行，以及该面板的 UI 状态，
 * 并在重新加载/重新挂载时把它们丢弃。权威的世界住在
 * app-api 之后的 `crates/state`；这里的任何东西都不得用来回答
 * 关于模拟的问题（没有 Zustand store、没有模块级缓存、没有
 * write-through）。面板中渲染的每个值要么是这些行之一，
 * 要么是为展示而从它们派生。
 *
 * 显式建模五种状态，因为 `docs/07-studio-ui-and-projection.md`
 * §3 要求每页具备它们：`loading`、`empty`、`ready`、`error`、
 * `backpressure`。`STALE_REVISION` 算一种错误，但它以
 * 自己的刷新入口渲染（见 `projection/errors.ts` 中的 `PROJECTION` 文案），而
 * 不是作为通用失败。
 *
 * 分页契约（JOB-0004 §5.3）：cursor 是不透明的，因此原样
 * 回显。§5.3 规则 6 使每个成功的页 `reset` 为 false，而
 * 规则 7 只在 `STALE_REVISION` 错误的
 * `details.page` 中交付 reset 页——因此传输层解码器会在成功
 * 信封上拒绝它。替换规则在此保留作为纵深防御：如果 reset
 * 页真的到达此 hook，旧行会被替换，绝不追加，否则
 * 列表会悄悄混入不同 revision。
 *
 * 每个请求都限定到一个 `worldId`（契约 §5.3 规则 1：`world_id` 是
 * 必填的，`docs/07` §3 要求查询键包含它）。该 id 是
 * hook 输入的一部分，因此切换世界会重跑第一页，
 * 而不是在新标题下显示上一个世界的行。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProjectionRow } from '@worldcreation/contracts';

import type { ProjectionPageOf, ProjectionQueryOptions } from '../projection/client';
import { explainProjectionError, type ProjectionFailure } from '../projection/errors';

export type PanelStatus = 'loading' | 'empty' | 'ready' | 'error' | 'backpressure';

export type PanelState<T> =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | {
      readonly status: 'ready';
      readonly rows: readonly T[];
      /** 信封 revision，u64 十进制字符串（契约 §5.3 第 3 项）。 */
      readonly revision: string;
      readonly nextCursor: string | null;
      readonly isLoadingMore: boolean;
      /** 续页以 `reset: true` 返回；旧行被丢弃。 */
      readonly wasReset: boolean;
    }
  | {
      readonly status: 'error';
      readonly failure: ProjectionFailure;
      /** 失败前已展示的行；第一页失败时为空。 */
      readonly rows: readonly T[];
    }
  | {
      readonly status: 'backpressure';
      readonly failure: ProjectionFailure;
      readonly rows: readonly T[];
    };

export interface UseProjectionPanelOptions<T extends ProjectionRow> {
  /** 每个请求都限定到的世界；冻结的命令参数要求它。 */
  readonly worldId: string;
  /** 某个视图的取数。稳定的身份让挂载副作用不会循环。 */
  readonly query: (options: ProjectionQueryOptions) => Promise<ProjectionPageOf<T>>;
  /** 请求的页大小；后端可能钳制。 */
  readonly pageLimit?: number;
}

export interface ProjectionPanel<T extends ProjectionRow> {
  readonly state: PanelState<T>;
  /** 从头取第一页；丢弃已加载的内容。 */
  readonly reload: () => void;
  /** 用最后一次成功应答的 cursor 取下一页。 */
  readonly loadMore: () => void;
}

const INITIAL_STATE: PanelState<never> = { status: 'loading' };

export function useProjectionPanel<T extends ProjectionRow>({
  worldId,
  query,
  pageLimit = 25,
}: UseProjectionPanelOptions<T>): ProjectionPanel<T> {
  const [state, setState] = useState<PanelState<T>>(INITIAL_STATE);
  const stateRef = useRef<PanelState<T>>(INITIAL_STATE);
  /** 单调请求令牌：只有仍是最新的应答才会被应用。 */
  const tokenRef = useRef(0);

  const commit = useCallback((next: PanelState<T>) => {
    stateRef.current = next;
    setState(next);
  }, []);

  const run = useCallback(
    async (mode: 'initial' | 'reload' | 'more'): Promise<void> => {
      const current = stateRef.current;
      const continuing = mode === 'more';
      if (continuing && !canLoadMore(current)) {
        return;
      }

      const retained: readonly T[] = continuing ? panelRows(current) : [];
      const cursor = continuing ? nextCursorOf(current) : null;

      const token = tokenRef.current + 1;
      tokenRef.current = token;
      commit(
        continuing && current.status === 'ready'
          ? { ...current, isLoadingMore: true }
          : { status: 'loading' },
      );

      let page: ProjectionPageOf<T>;
      try {
        page = await query({ worldId, cursor, limit: pageLimit });
      } catch (error: unknown) {
        if (tokenRef.current !== token) {
          return;
        }
        const failure = explainProjectionError(error);
        commit(
          failure.kind === 'backpressure'
            ? { status: 'backpressure', failure, rows: retained }
            : { status: 'error', failure, rows: retained },
        );
        return;
      }

      if (tokenRef.current !== token) {
        return;
      }

      // 过期的 cursor 交给我们一页新的第一页：替换，绝不追加。
      const rows = page.reset && continuing ? page.rows : [...retained, ...page.rows];
      if (rows.length === 0) {
        commit({ status: 'empty' });
        return;
      }
      commit({
        status: 'ready',
        rows,
        revision: page.revision,
        nextCursor: page.next_cursor,
        isLoadingMore: false,
        wasReset: page.reset && continuing,
      });
    },
    [commit, pageLimit, query, worldId],
  );

  useEffect(() => {
    void run('initial');
    return () => {
      // 作废任何在途应答，使已卸载的面板绝不提交。
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run('reload');
  }, [run]);

  const loadMore = useCallback(() => {
    void run('more');
  }, [run]);

  return { state, reload, loadMore };
}

/** 此刻是否可以请求另一页。 */
export function canLoadMore<T>(state: PanelState<T>): boolean {
  return state.status === 'ready' && state.nextCursor !== null && !state.isLoadingMore;
}

/**
 * 面板当前展示的行，包括加载更多失败后仍保留的行，
 * 因此瞬时失败绝不会清空用户仍可阅读的数据。
 * 仅供展示：这些行是视图缓存，不是权威。
 */
export function panelRows<T>(state: PanelState<T>): readonly T[] {
  switch (state.status) {
    case 'ready':
    case 'error':
    case 'backpressure':
      return state.rows;
    default:
      return [];
  }
}

function nextCursorOf<T>(state: PanelState<T>): string | null {
  return state.status === 'ready' ? state.nextCursor : null;
}
