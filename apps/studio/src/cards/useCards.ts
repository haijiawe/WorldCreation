/**
 * 卡片面板的状态机（JOB-0027、CAP-079）。
 *
 * 读卡片是两次读取而非一次，且它们独立失败：
 *
 *   * the list (`list_character_cards`) is what the panel says "N 张卡片，其中 M 张读不出来"
 *     的对象，空状态也来自这里——空列表意味着
 *     世界确实没有导出的卡片，绝不是读取失败了；
 *   * 详情（`get_character_card`）是对单张卡的第二次读取，因此列表可能
 *     比详情更旧：卡片可能在两次读取之间消失，所以详情
 *     有自己的错误状态，而不是清空列表。
 *
 * 两次读取都遵循 `docs/07-studio-ui-and-projection.md` §3 的五状态契约。
 * `backpressure` 状态是从失败类型派生的，而非在此决定：
 * `projection/errors.ts` 里的共享目录拥有那个判定。
 *
 * 陈旧性纪律：每次读取都带一个单调令牌，令牌
 * 不再是当前值的响应会被丢弃。这能防止慢的首次列表覆盖
 * 更快的重载，也让卸载安全，无需“是否已挂载”标志。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProjectionFailure } from '../projection/errors';
import type { CardsClient, CharacterCardList, CharacterCardView } from './client';
import { explainCardsError } from './errors';

/** 列表读取：五种状态，`ready` 时带 payload。 */
export type CardsListState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready'; readonly list: CharacterCardList }
  | { readonly status: 'error'; readonly failure: ProjectionFailure }
  | { readonly status: 'backpressure'; readonly failure: ProjectionFailure };

/** * 详情读取：在选中卡片之前为 `idle`。 */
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
  /** * 重新读取列表（每个非就绪列表状态的重载按钮）。 */
  readonly reload: () => void;
  /** * 重新读取选中的卡片。 */
  readonly reloadDetail: () => void;
  /** * 选中一张卡，传 `null` 则清除选择。 */
  readonly selectCard: (cardId: string | null) => void;
}

/** * 把拒绝映射到它该落入的失败状态（两次读取共用）。 */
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
 * 读取一个世界的卡片，并按需读取一张卡的全文。
 *
 * `worldId` 是必填的：与叙事查询不同，这条 command 没有“屏幕上的世界”形式，
 * 面板只在选中世界之后才挂载。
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
      // 此后该 effect 的任何响应都已过期，卸载之后也一样。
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