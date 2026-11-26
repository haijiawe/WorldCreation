/**
 * Panel-local state for the "recently rejected proposals" sub-list.
 *
 * Kept separate from `useAiPanel` on purpose: the rejection rows come from the
 * existing `event_feed` projection, not from `ai_status`, and a failure to read
 * them must only degrade this list — never the AI panel's own status, and never
 * the world page's three projection panels. Its three states are therefore
 * sub-states inside the AI panel, not a second five-state contract.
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
 * Reads the newest rejection rows at most once per `(source, limit)` pair.
 *
 * A `null` source means "not wired" (no world selected yet in a caller that did
 * not pass a feed): that is an empty list, not an error — there is nothing to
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