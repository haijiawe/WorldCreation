// Selection + local validation for the batch card export.
//
// Split from the runner (`cardBatchExport.ts`) so the two refusals that must
// never reach the host live in one obvious place: an empty selection and a blank
// destination. Both set `refusal` and return *before* `runCardBatchExport` is
// called, which is what the tests assert by watching the injectable client
// record zero calls.
//
// The hook owns the selection as an insertion-ordered array, not a Set: the
// outcome list must follow the order the user ticked the boxes in, and a Set's
// iteration order happens to be insertion order too but reads as unordered intent.

import { useCallback, useState } from 'react';
import type { CardsClient, CharacterCardSummary } from './client';
import { runCardBatchExport, type CardBatchOutcome } from './cardBatchRunner';

/** Why the panel refused to start a batch without calling the host. */
export type CardBatchRefusal = 'no-selection' | 'no-destination';

/** Everything `CardBatchExport` needs to render and to act. */
export interface CardBatchController {
  /** Selected card ids, in the order they were ticked. */
  readonly selected: readonly string[];
  readonly destination: string;
  readonly busy: boolean;
  readonly refusal: CardBatchRefusal | null;
  /** The last finished batch, or null. Cleared whenever the inputs change. */
  readonly outcome: CardBatchOutcome | null;
  readonly isSelected: (cardId: string) => boolean;
  readonly toggle: (cardId: string) => void;
  /**
   * 用给定的 id 列表**整体替换**当前勾选（画廊的「全选可读卡」用它）。
   *
   * 只替换、不追加：全选按钮连点两次不该把同一批卡选两遍，而调用方给的是它此刻认定的
   * 「可读卡全集」，所以整体替换才是幂等的。
   */
  readonly selectMany: (cardIds: readonly string[]) => void;
  /** 清空勾选。结果报告一并清掉——它描述的是上一批，不该继续挂在空选择上。 */
  readonly clear: () => void;
  readonly setDestination: (destination: string) => void;
  readonly run: () => Promise<void>;
}

export interface UseCardBatchExportOptions {
  readonly client: CardsClient;
  readonly worldId: string;
  /** The cards currently listed. Only used to resolve ids at run time. */
  readonly cards: readonly CharacterCardSummary[];
}

export function useCardBatchExport(options: UseCardBatchExportOptions): CardBatchController {
  const { client, worldId, cards } = options;
  const [selected, setSelected] = useState<readonly string[]>([]);
  const [destination, setDestinationState] = useState('');
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<CardBatchRefusal | null>(null);
  const [outcome, setOutcome] = useState<CardBatchOutcome | null>(null);

  // Changing the inputs clears the last report. Keeping it would leave a summary
  // on screen that describes a batch the current selection no longer matches —
  // the same kind of quiet lie the partial-failure rule exists to prevent.
  const toggle = useCallback((cardId: string) => {
    setSelected((previous) =>
      previous.includes(cardId)
        ? previous.filter((id) => id !== cardId)
        : [...previous, cardId],
    );
    setRefusal(null);
    setOutcome(null);
  }, []);

  const selectMany = useCallback((cardIds: readonly string[]) => {
    // 复制一份：调用方传进来的可能是一个每渲染都新建的数组，直接存进 state 会让
    // `isSelected`/`run` 的依赖随渲染抖动，尽管内容没变。
    setSelected([...cardIds]);
    setRefusal(null);
    setOutcome(null);
  }, []);

  const clear = useCallback(() => {
    setSelected([]);
    setRefusal(null);
    setOutcome(null);
  }, []);

  const setDestination = useCallback((value: string) => {
    setDestinationState(value);
    setRefusal(null);
    setOutcome(null);
  }, []);

  const isSelected = useCallback(
    (cardId: string) => selected.includes(cardId),
    [selected],
  );

  const run = useCallback(async () => {
    if (busy) {
      return;
    }

    // Resolve the selection against the current list *in selection order*. An id
    // whose card vanished after a reload is simply dropped: there is nothing left
    // to export, and inventing a row for it would be a report about a card that
    // does not exist.
    const byId = new Map(cards.map((card) => [card.card_id, card]));
    const chosen: CharacterCardSummary[] = [];
    for (const cardId of selected) {
      const card = byId.get(cardId);
      if (card !== undefined) {
        chosen.push(card);
      }
    }

    if (chosen.length === 0) {
      setRefusal('no-selection');
      setOutcome(null);
      return;
    }
    if (destination.trim().length === 0) {
      setRefusal('no-destination');
      setOutcome(null);
      return;
    }

    setRefusal(null);
    setBusy(true);
    try {
      const result = await runCardBatchExport({ client, worldId, destination, cards: chosen });
      setOutcome(result);
    } finally {
      // `runCardBatchExport` does not throw for card-level refusals, so this is
      // belt-and-braces for a bug in the runner rather than an expected path.
      setBusy(false);
    }
  }, [busy, cards, client, destination, selected, worldId]);

  return {
    selected,
    destination,
    busy,
    refusal,
    outcome,
    isSelected,
    toggle,
    selectMany,
    clear,
    setDestination,
    run,
  };
}
