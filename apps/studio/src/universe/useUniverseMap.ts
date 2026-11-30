/**
 * 星图页面数据 hook：一个种子、一条 cursor 链、五个状态。
 *
 * 它刻意不是 `pages/useProjectionPanel`：那个 hook 绑定的是
 * `world_id` 和一个 `ProjectionRow` 联合类型，而星图绑定的是种子，
 * 并携带三个层级（页 → 星系 → 行星）。这条*纪律*是同一种，
 * 因为分页规则就是同一套 JOB-0004 §5.3 的规则：
 *
 * - 每个请求恰好携带一个 cursor，而该 cursor 是后端铸出来的
 *   `next_cursor`——绝不是手工拼的 offset；
 * - “加载更多”是追加，它从不重新拉取或重新排序；
 * - 在更新请求发出之后才到达的应答会被丢弃
 *   (monotonic token), so a slow first page cannot overwrite a fast second one;
 * - 空的一页是 `empty`，不是零行的 `ready`，也绝不是错误；
 * - `BACKPRESSURE` 是它自己的状态，不是笼统的失败；
 * - 失败的“加载更多”保留屏幕上已有的星系（retained），因此
 *   用户不会失去正在阅读的那一页。
 *
 * 这个 hook 只持有它拉取过的那些页的行。这里不跨种子缓存
 * 任何东西，也不写回任何地方：§4.3 要求地图是种子的
 * 纯函数，由后端每次调用重新生成。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProjectionFailure } from '../projection/errors';
import { type UniverseMapClient, UNIVERSE_MAP_DEFAULT_LIMIT } from './client';
import { explainUniverseError } from './errors';
import type { StarSystemRow, UniverseMapPage } from './types';

/** 星图面板的五个可见状态。 */
export type UniverseMapStatus = 'loading' | 'empty' | 'ready' | 'error' | 'backpressure';

/**
 * 每个可见情形对应一个状态。
 *
 * `systems` 在失败状态上也会携带：扩展列表失败
 * 不得刷白已经加载（且仍然正确）的星系。
 */
export type UniverseMapState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | {
      readonly status: 'ready';
      readonly page: UniverseMapPage;
      readonly systems: StarSystemRow[];
      readonly nextCursor: string | null;
      readonly isLoadingMore: boolean;
      /** 屏幕上有多少页；仅供分页器展示信息。 */
      readonly pagesLoaded: number;
    }
  | { readonly status: 'error'; readonly failure: ProjectionFailure; readonly systems: StarSystemRow[] }
  | {
      readonly status: 'backpressure';
      readonly failure: ProjectionFailure;
      readonly systems: StarSystemRow[];
    };

export interface UseUniverseMapOptions {
  readonly client: UniverseMapClient;
  /** * 已提交的搜索种子（十进制 u64 文本）。改动它会从第一页重新开始。 */
  readonly seed: string;
  /** * 每页星系数；§4.3 把它限在 64，客户端拒绝其他取值。 */
  readonly pageLimit?: number;
}

export interface UseUniverseMapResult {
  readonly state: UniverseMapState;
  /** * 从第一页重新加载该种子。 */
  readonly reload: () => void;
  /** * 若 `next_cursor` 表明还有，则追加下一页。 */
  readonly loadMore: () => void;
}

/** * 在一次重新加载/加载更多期间，把种子与 cursor 链保存在同一处。 */
interface Accumulated {
  readonly page: UniverseMapPage;
  readonly systems: StarSystemRow[];
  readonly nextCursor: string | null;
  readonly pagesLoaded: number;
}

export function useUniverseMap({
  client,
  seed,
  pageLimit = UNIVERSE_MAP_DEFAULT_LIMIT,
}: UseUniverseMapOptions): UseUniverseMapResult {
  const [state, setState] = useState<UniverseMapState>({ status: 'loading' });

  // 为回调镜像 `state`，使“加载更多”读到最新的 cursor，
  // 而不必让回调依赖（并为）每次渲染重新创建。
  const stateRef = useRef<UniverseMapState>(state);
  stateRef.current = state;

  // 单调请求令牌：来自更早请求的应答会被丢弃，而不是
  // 覆盖更新的那份。卸载时与种子变化时也会递增。
  const tokenRef = useRef(0);
  const accumulatedRef = useRef<Accumulated | null>(null);

  const run = useCallback(
    async (mode: 'initial' | 'more') => {
      const token = tokenRef.current + 1;
      tokenRef.current = token;

      const continuing = mode === 'more';
      const previous = continuing ? accumulatedRef.current : null;
      if (continuing && (previous === null || previous.nextCursor === null)) {
        return;
      }

      if (continuing) {
        setState((current) =>
          current.status === 'ready' ? { ...current, isLoadingMore: true } : current,
        );
      } else {
        accumulatedRef.current = null;
        setState({ status: 'loading' });
      }

      try {
        const page = await client.loadUniverseMap({
          universeSeed: seed,
          cursor: previous?.nextCursor ?? null,
          limit: pageLimit,
        });
        if (tokenRef.current !== token) {
          return;
        }

        const systems = previous === null ? page.systems : [...previous.systems, ...page.systems];
        const accumulated: Accumulated = {
          page: previous === null ? page : { ...page, systems },
          systems,
          nextCursor: page.next_cursor,
          pagesLoaded: (previous?.pagesLoaded ?? 0) + 1,
        };
        accumulatedRef.current = accumulated;

        setState(
          systems.length === 0
            ? { status: 'empty' }
            : {
                status: 'ready',
                page: accumulated.page,
                systems,
                nextCursor: accumulated.nextCursor,
                isLoadingMore: false,
                pagesLoaded: accumulated.pagesLoaded,
              },
        );
      } catch (error: unknown) {
        if (tokenRef.current !== token) {
          return;
        }
        const failure = explainUniverseError(error);
        const retained = accumulatedRef.current?.systems ?? [];
        setState(
          failure.kind === 'backpressure'
            ? { status: 'backpressure', failure, systems: retained }
            : { status: 'error', failure, systems: retained },
        );
      }
    },
    [client, seed, pageLimit],
  );

  useEffect(() => {
    void run('initial');
    return () => {
      // 任何在途应答现在都已过期：种子（或那一页）已经没了。
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run('initial');
  }, [run]);

  const loadMore = useCallback(() => {
    const current = stateRef.current;
    if (current.status !== 'ready' || current.isLoadingMore || current.nextCursor === null) {
      return;
    }
    void run('more');
  }, [run]);

  return { state, reload, loadMore };
}

/** Whether the pager should offer "加载更多" for this state. */
export function canLoadMore(state: UniverseMapState): boolean {
  return state.status === 'ready' && state.nextCursor !== null && !state.isLoadingMore;
}

/** * 任意状态下要渲染的星系（loading/empty 时为空）。 */
export function visibleSystems(state: UniverseMapState): StarSystemRow[] {
  switch (state.status) {
    case 'ready':
    case 'error':
    case 'backpressure':
      return state.systems;
    default:
      return [];
  }
}