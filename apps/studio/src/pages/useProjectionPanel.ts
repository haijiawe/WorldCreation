/**
 * Page-local projection state for one world panel.
 *
 * IMPORTANT: this hook is NOT a world-state store. It holds exactly the rows of
 * the pages fetched for the current panel plus the UI status of that panel, and
 * it throws them away on reload/remount. The authoritative world lives in
 * `crates/state` behind app-api; nothing here may be used to answer questions
 * about the simulation (no Zustand store, no module-level cache, no
 * write-through). Every value rendered in the panel is either one of these rows
 * or derived from them for display only.
 *
 * Five states are modelled explicitly because `docs/07-studio-ui-and-projection.md`
 * §3 requires them per page: `loading`, `empty`, `ready`, `error`,
 * `backpressure`. `STALE_REVISION` is a sort of error but is rendered with its
 * own refresh affordance (see `PROJECTION` copy in `projection/errors.ts`), not
 * as a generic failure.
 *
 * Pagination contract (JOB-0004 §5.3): the cursor is opaque, so it is echoed
 * back verbatim. §5.3 rule 6 makes `reset` false on every successful page, and
 * rule 7 delivers a reset page only inside a `STALE_REVISION` error's
 * `details.page` — which the transport decoder therefore rejects on a success
 * envelope. The replacement rule is kept here as defence in depth: if a reset
 * page ever reaches this hook, the old rows are REPLACED, never appended, or the
 * list would silently mix revisions.
 *
 * Every request is scoped to one `worldId` (contract §5.3 rule 1: `world_id` is
 * mandatory, and `docs/07` §3 requires the query key to contain it). The id is
 * part of the hook's inputs, so switching worlds re-runs the first page instead
 * of showing the previous world's rows under the new title.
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
      /** Envelope revision, a u64 decimal string (contract §5.3 item 3). */
      readonly revision: string;
      readonly nextCursor: string | null;
      readonly isLoadingMore: boolean;
      /** A continuation page came back with `reset: true`; old rows were dropped. */
      readonly wasReset: boolean;
    }
  | {
      readonly status: 'error';
      readonly failure: ProjectionFailure;
      /** Rows already shown before the failure; empty when the first page failed. */
      readonly rows: readonly T[];
    }
  | {
      readonly status: 'backpressure';
      readonly failure: ProjectionFailure;
      readonly rows: readonly T[];
    };

export interface UseProjectionPanelOptions<T extends ProjectionRow> {
  /** World every request is scoped to; required by the frozen command args. */
  readonly worldId: string;
  /** One view's fetch. Stable identity keeps the mount effect from looping. */
  readonly query: (options: ProjectionQueryOptions) => Promise<ProjectionPageOf<T>>;
  /** Requested page size; the backend may cap it. */
  readonly pageLimit?: number;
}

export interface ProjectionPanel<T extends ProjectionRow> {
  readonly state: PanelState<T>;
  /** First page from scratch; discards whatever was loaded. */
  readonly reload: () => void;
  /** Next page using the cursor of the last successful response. */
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
  /** Monotonic request token: a response is applied only if it is still newest. */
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

      // An expired cursor hands us a fresh first page: replace, never append.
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
      // Invalidate any in-flight response so an unmounted panel never commits.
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

/** Whether another page can be requested right now. */
export function canLoadMore<T>(state: PanelState<T>): boolean {
  return state.status === 'ready' && state.nextCursor !== null && !state.isLoadingMore;
}

/**
 * The rows currently displayed by a panel, including rows retained after a
 * failed load-more so a transient failure never blanks data the user can still
 * read. Display-only: these rows are a view cache, not authority.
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
