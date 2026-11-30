// 批量卡片导出的选择与本地校验。
//
// 从执行器（`cardBatchExport.ts`）中分出，使两个必然
// 不会触达宿主的拒绝集中在一处显而易见的地方：空选择与空白的
// 目标目录。两者都设置 `refusal`，并在调用 `runCardBatchExport` *之前*
// 返回，测试正是通过观察可注入客户端记录到零次调用来断言
// 这一点。
//
// 这个 hook 以插入有序数组而非 Set 持有选择：
// 结果列表必须跟随用户勾选方框的顺序，而 Set 的
// 迭代顺序碰巧也是插入顺序，但读起来像“顺序无关”的意图。

import { useCallback, useState } from 'react';
import type { CardsClient, CharacterCardSummary } from './client';
import { runCardBatchExport, type CardBatchOutcome } from './cardBatchRunner';

/** 面板在未调用宿主的情况下拒绝开始一批的原因。 */
export type CardBatchRefusal = 'no-selection' | 'no-destination';

/** `CardBatchExport` 渲染与行动所需的全部内容。 */
export interface CardBatchController {
  /** 选中的 card id，按被勾选的顺序排列。 */
  readonly selected: readonly string[];
  readonly destination: string;
  readonly busy: boolean;
  readonly refusal: CardBatchRefusal | null;
  /** 最后完成的批次，或 null。输入一变就清空。 */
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
  /** 当前列出的卡片。只在运行时用于解析 id。 */
  readonly cards: readonly CharacterCardSummary[];
}

export function useCardBatchExport(options: UseCardBatchExportOptions): CardBatchController {
  const { client, worldId, cards } = options;
  const [selected, setSelected] = useState<readonly string[]>([]);
  const [destination, setDestinationState] = useState('');
  const [busy, setBusy] = useState(false);
  const [refusal, setRefusal] = useState<CardBatchRefusal | null>(null);
  const [outcome, setOutcome] = useState<CardBatchOutcome | null>(null);

  // 输入一变就会清空上一份报告。留着它会让屏幕上留下一份摘要，
  // 它描述的是一个与当前选择已不匹配的批次——
  // 正是“部分失败”规则旨在防止的那类安静的谎言。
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

    // 按*选择顺序*对照当前列表解析选择。一个 id
    // 若其卡片在重载后消失，就直接丢弃：没有剩下
    // 可以导出的东西，为它凭空造一行只会变成一份关于
    // 并不存在的卡片的报告。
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
      // `runCardBatchExport` 不会为卡片级拒绝抛错，因此这是
      // 针对执行器 bug 的双保险，而不是一条预期路径。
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
