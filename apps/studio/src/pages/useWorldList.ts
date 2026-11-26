/**
 * The world list that makes the world page reachable at all.
 *
 * `list_worlds()` is the projection page's real entry point (contract §5.3 item
 * 11). Without it the page had no way to learn a `world_id`, and `world_id` is
 * now mandatory on every projection query (§5.3 item 1), so the list must be
 * settled BEFORE any panel mounts: the page selects one world from this list and
 * keys its projection queries by that id (`docs/07` §3).
 *
 * The state is the same five-state shape the panels use (`loading` / `empty` /
 * `ready` / `error` / `backpressure`, `docs/07` §3) rather than a page-specific
 * sixth one; an empty list is a real empty state ("no world exists yet"), not an
 * error and not a silent "nothing selected".
 *
 * Like `useProjectionPanel`, this hook holds display state only: the list is
 * re-read on demand and never cached globally, and the selection is UI state,
 * not world state.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { WorldProjectionClient } from '../projection/client';
import { explainProjectionError } from '../projection/errors';
import type { WorldSummary } from '@worldcreation/contracts';
import type { StatusView } from './panelStates';

/** The world list's five states; identical shape to a panel's. */
export type WorldListState = StatusView;

export interface UseWorldListOptions {
  readonly client: WorldProjectionClient;
  /**
   * World the page would like selected (e.g. from a route or a previous
   * session). Used only if it is still present; otherwise the first world wins.
   */
  readonly preferredId?: string | null;
}

export interface WorldList {
  readonly state: WorldListState;
  /** Worlds from the last successful listing; empty until one succeeds. */
  readonly worlds: readonly WorldSummary[];
  /** World every projection query is scoped to; `null` when none is selected. */
  readonly selectedId: string | null;
  readonly select: (worldId: string) => void;
  readonly reload: () => void;
}

export function useWorldList({ client, preferredId = null }: UseWorldListOptions): WorldList {
  const [state, setState] = useState<WorldListState>({ status: 'loading' });
  const [worlds, setWorlds] = useState<readonly WorldSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  /** Latest selection for the async resolver, without re-creating `run`. */
  const selectedRef = useRef<string | null>(null);
  /** Monotonic request token: only the newest listing may commit. */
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
        // A real empty state: nothing to select, so no projection query is sent.
        commitSelection(null);
        setState({ status: 'empty' });
        return;
      }

      // On the first listing the caller's preference wins; on a reload the
      // user's current choice wins so a refresh does not yank the page to
      // another world. Either way the id must still exist in the new list.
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
      // Invalidate any in-flight listing so an unmounted page never commits.
      tokenRef.current += 1;
    };
  }, [run]);

  const reload = useCallback(() => {
    void run('reload');
  }, [run]);

  const select = useCallback(
    (worldId: string) => {
      // Selecting a world that is no longer listed would produce queries for a
      // world the backend just told us does not exist.
      if (!worlds.some((world) => world.world_id === worldId)) {
        return;
      }
      commitSelection(worldId);
    },
    [commitSelection, worlds],
  );

  return { state, worlds, selectedId, select, reload };
}

/** First candidate that is still listed, else the first world, else null. */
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
