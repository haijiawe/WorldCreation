/**
 * The star-map page's data hook: one seed, one cursor chain, the five states.
 *
 * It is deliberately NOT `pages/useProjectionPanel`: that hook is bound to a
 * `world_id` and a `ProjectionRow` union, while a star map is bound to a seed and
 * carries three levels (page → system → planet). The *discipline* is the same one,
 * because the paging rules are the same JOB-0004 §5.3 rules:
 *
 * - every request carries exactly one cursor, and that cursor is a `next_cursor`
 *   the backend minted — never a hand-built offset;
 * - "load more" appends, it never re-fetches or re-sorts;
 * - a response that arrives after a newer request was started is discarded
 *   (monotonic token), so a slow first page cannot overwrite a fast second one;
 * - an empty page is `empty`, not `ready` with zero rows, and never an error;
 * - `BACKPRESSURE` is its own state, not a generic failure;
 * - a failed "load more" keeps the systems already on screen (retained), so the
 *   user does not lose the page they were reading.
 *
 * The hook holds only the rows of the pages it fetched. Nothing here is cached
 * across seeds or written back anywhere: §4.3 makes the map a pure function of
 * the seed, regenerated per call by the backend.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProjectionFailure } from '../projection/errors';
import { type UniverseMapClient, UNIVERSE_MAP_DEFAULT_LIMIT } from './client';
import { explainUniverseError } from './errors';
import type { StarSystemRow, UniverseMapPage } from './types';

/** The five visible states of the star-map panel. */
export type UniverseMapStatus = 'loading' | 'empty' | 'ready' | 'error' | 'backpressure';

/**
 * One state per visible case.
 *
 * `systems` is carried on the failure states too: a failure to extend the list
 * must not blank the systems that already loaded (and are still correct).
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
      /** How many pages are on screen; purely informational for the pager. */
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
  /** Committed search seed (decimal u64 text). Changing it restarts at page one. */
  readonly seed: string;
  /** Systems per page; §4.3 caps it at 64 and the client refuses anything else. */
  readonly pageLimit?: number;
}

export interface UseUniverseMapResult {
  readonly state: UniverseMapState;
  /** Reload this seed from the first page. */
  readonly reload: () => void;
  /** Append the next page, if `next_cursor` says there is one. */
  readonly loadMore: () => void;
}

/** Keeps the seed and the cursor chain in one place across a reload/load-more. */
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

  // Mirrors `state` for the callbacks, so "load more" reads the newest cursor
  // without making the callbacks depend on (and re-create for) every render.
  const stateRef = useRef<UniverseMapState>(state);
  stateRef.current = state;

  // Monotonic request token: a response from an older request is dropped instead
  // of overwriting a newer one. Also bumped on unmount and on seed change.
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
      // Any in-flight response is now stale: the seed (or the page) is gone.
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

/** The systems to render for any state (empty for loading/empty). */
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