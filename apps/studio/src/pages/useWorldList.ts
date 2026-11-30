/**
 * 让世界页面至少可达的那个世界列表。
 *
 * `list_worlds()` 是 projection 页面的真正入口（contract §5.3 第
 * 11 项）。没有它，页面就无法得知 `world_id`，而 `world_id` 现在
 * 在每条 projection 查询上都是必填的（§5.3 第 1 项），所以这个列表必须
 * 在任何面板挂载**之前**确定：页面从该列表选出一个世界，并用
 * 该 id 给它的 projection 查询做键（`docs/07` §3）。
 *
 * 状态沿用面板所用的同一种五态结构（`loading` / `empty` /
 * `ready` / `error` / `backpressure`，`docs/07` §3），而不是页面专有的
 * 第六态；空列表是真正的空状态（“尚不存在世界”），不是
 * 错误，也不是无声的“什么都没选中”。
 *
 * 与 `useProjectionPanel` 一样，这个 hook 只持有显示状态：列表
 * 按需重读，从不全局缓存，而选中是 UI 状态，
 * 不是世界状态。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { WorldProjectionClient } from '../projection/client';
import { explainProjectionError } from '../projection/errors';
import type { WorldSummary } from '@worldcreation/contracts';
import type { StatusView } from './panelStates';

/** 世界列表的五种状态；与面板的形状相同。 */
export type WorldListState = StatusView;

export interface UseWorldListOptions {
  readonly client: WorldProjectionClient;
  /**
   * 页面希望选中的世界（例如来自路由或上一次
   * 会话）。仅在它仍然存在时使用；否则第一个世界胜出。
   */
  readonly preferredId?: string | null;
}

export interface WorldList {
  readonly state: WorldListState;
  /** 最近一次成功列出得到的世界；在成功之前为空。 */
  readonly worlds: readonly WorldSummary[];
  /** * 每条 projection 查询所属的世界；未选中时为 `null`。 */
  readonly selectedId: string | null;
  readonly select: (worldId: string) => void;
  readonly reload: () => void;
}

export function useWorldList({ client, preferredId = null }: UseWorldListOptions): WorldList {
  const [state, setState] = useState<WorldListState>({ status: 'loading' });
  const [worlds, setWorlds] = useState<readonly WorldSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  /** * 供异步解析器使用的最新选择，不必重建 `run`。 */
  const selectedRef = useRef<string | null>(null);
  /** * 单调递增的请求 token：只有最新的列表才能提交。 */
  const tokenRef = useRef(0);

  const commitSelection = useCallback((worldId: string | null) => {
    selectedRef.current = worldId;
    setSelectedId(worldId);
  }, []);

  const run = useCallback(
    async (mode: 'initial' | 'reload'): Promise<void> => {
      const token = tokenRef.current + 1;
      tokenRef.current = token;
      setState({ status: 'loading' });

      let listed: WorldSummary[];
      try {
        listed = await client.listWorlds();
      } catch (error: unknown) {
        if (tokenRef.current !== token) {
          return;
        }
        const failure = explainProjectionError(error);
        setState(
          failure.kind === 'backpressure'
            ? { status: 'backpressure', failure }
            : { status: 'error', failure },
        );
        return;
      }

      if (tokenRef.current !== token) {
        return;
      }

      setWorlds(listed);
      if (listed.length === 0) {
        // 真正的空状态：没有可选项，所以不发任何 projection 查询。
        commitSelection(null);
        setState({ status: 'empty' });
        return;
      }

      // 首次列表时调用方的偏好胜出；重载时
      // 用户当前的选择胜出，好让刷新不把页面拽到
      // 另一个世界。无论哪种情况，该 id 都必须仍存在于新列表中。
      const candidates =
        mode === 'initial' ? [preferredId, selectedRef.current] : [selectedRef.current, preferredId];
      commitSelection(pickSelection(listed, candidates));
      setState({ status: 'ready' });
    },
    [client, commitSelection, preferredId],
  );

  useEffect(() => {
    void run('initial');
    return () => {
      // 作废任何在途列表，好让已卸载的页面永不提交。
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run('reload');
  }, [run]);

  const select = useCallback(
    (worldId: string) => {
      // 选中一个已不再列出的世界，会产生指向
      // 后端刚刚告知不存在的世界的查询。
      if (!worlds.some((world) => world.world_id === worldId)) {
        return;
      }
      commitSelection(worldId);
    },
    [commitSelection, worlds],
  );

  return { state, worlds, selectedId, select, reload };
}

/** * 第一个仍在列表中的候选，否则第一个世界，否则 null。 */
function pickSelection(
  worlds: readonly WorldSummary[],
  candidates: readonly (string | null | undefined)[],
): string | null {
  for (const candidate of candidates) {
    if (candidate != null && worlds.some((world) => world.world_id === candidate)) {
      return candidate;
    }
  }
  return worlds[0]?.world_id ?? null;
}
