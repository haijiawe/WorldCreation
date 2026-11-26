/**
 * The card panel's state machine (JOB-0027, CAP-079).
 *
 * Reading cards is two reads, not one, and they fail independently:
 *
 *   * the list (`list_character_cards`) is what the panel says "N 张卡片，其中 M 张读不出来"
 *     about, and it is also where the empty state comes from — an empty list means the
 *     world really has no exported cards, never that a read failed;
 *   * the detail (`get_character_card`) is a second read of one card, so the list can be
 *     older than the detail: a card can disappear between the two, which is why the detail
 *     has its own error state instead of clearing the list.
 *
 * Both reads follow the five-state contract of `docs/07-studio-ui-and-projection.md` §3.
 * The `backpressure` state is derived from the failure kind rather than decided here: the
 * shared catalog in `projection/errors.ts` owns that verdict.
 *
 * Staleness discipline: each read carries a monotonic token, and a response whose token is
 * no longer the current one is dropped. That keeps a slow first list from overwriting a
 * faster reload, and it makes unmount safe without an "is mounted" flag.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProjectionFailure } from '../projection/errors';
import type { CardsClient, CharacterCardList, CharacterCardView } from './client';
import { explainCardsError } from './errors';

/** The list read: the five states, with the payload on `ready`. */
export type CardsListState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready'; readonly list: CharacterCardList }
  | { readonly status: 'error'; readonly failure: ProjectionFailure }
  | { readonly status: 'backpressure'; readonly failure: ProjectionFailure };

/** The detail read: `idle` until a card is selected. */
export type CardDetailState =
  | { readonly status: 'idle' }
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly view: CharacterCardView }
  | { readonly status: 'error'; readonly failure: ProjectionFailure }
  | { readonly status: 'backpressure'; readonly failure: ProjectionFailure };

export interface UseCardsOptions {
  readonly client: CardsClient;
  readonly worldId: string;
}

export interface UseCardsResult {
  readonly state: CardsListState;
  readonly selectedCardId: string | null;
  readonly detail: CardDetailState;
  /** Re-reads the list (the reload button of every non-ready list state). */
  readonly reload: () => void;
  /** Re-reads the selected card. */
  readonly reloadDetail: () => void;
  /** Selects a card, or `null` to clear the selection. */
  readonly selectCard: (cardId: string | null) => void;
}

/** Maps a rejection to the failure state it belongs in (shared by both reads). */
function failureState(
  failure: ProjectionFailure,
): { readonly status: 'error'; readonly failure: ProjectionFailure } | {
  readonly status: 'backpressure';
  readonly failure: ProjectionFailure;
} {
  return failure.kind === 'backpressure'
    ? { status: 'backpressure', failure }
    : { status: 'error', failure };
}

/**
 * Reads one world's cards and, on demand, one card's full text.
 *
 * `worldId` is required: unlike the narrative query there is no "world on screen" form of
 * this command, and the panel is only mounted once a world is selected.
 */
export function useCards({ client, worldId }: UseCardsOptions): UseCardsResult {
  const [state, setState] = useState<CardsListState>({ status: 'loading' });
  const [selectedCardId, setSelectedCardId] = useState<string | null>(null);
  const [detail, setDetail] = useState<CardDetailState>({ status: 'idle' });
  const [listNonce, setListNonce] = useState(0);
  const [detailNonce, setDetailNonce] = useState(0);

  const listTokenRef = useRef(0);
  const detailTokenRef = useRef(0);

  useEffect(() => {
    const token = (listTokenRef.current += 1);
    setState({ status: 'loading' });

    void (async () => {
      try {
        const list = await client.listCards({ worldId });
        if (listTokenRef.current !== token) {
          return;
        }
        setState(list.total === 0 ? { status: 'empty' } : { status: 'ready', list });
      } catch (error) {
        if (listTokenRef.current !== token) {
          return;
        }
        const failure = explainCardsError(error);
        setState(failureState(failure));
      }
    })();

    return () => {
      // Any later response for this effect is stale, including after unmount.
      listTokenRef.current += 1;
    };
  }, [client, worldId, listNonce]);

  useEffect(() => {
    if (selectedCardId === null) {
      setDetail({ status: 'idle' });
      return;
    }

    const token = (detailTokenRef.current += 1);
    setDetail({ status: 'loading' });

    void (async () => {
      try {
        const view = await client.getCard({ worldId, cardId: selectedCardId });
        if (detailTokenRef.current !== token) {
          return;
        }
        setDetail({ status: 'ready', view });
      } catch (error) {
        if (detailTokenRef.current !== token) {
          return;
        }
        const failure = explainCardsError(error);
        setDetail(failureState(failure));
      }
    })();

    return () => {
      detailTokenRef.current += 1;
    };
  }, [client, worldId, selectedCardId, detailNonce]);

  const reload = useCallback(() => {
    setListNonce((nonce) => nonce + 1);
  }, []);

  const reloadDetail = useCallback(() => {
    setDetailNonce((nonce) => nonce + 1);
  }, []);

  return {
    state,
    selectedCardId,
    detail,
    reload,
    reloadDetail,
    selectCard: setSelectedCardId,
  };
}