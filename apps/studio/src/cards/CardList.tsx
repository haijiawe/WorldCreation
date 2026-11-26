/**
 * The card list: one row per card directory the world holds (JOB-0027, CAP-079).
 *
 * What a row shows, and why:
 *
 *   * the card's own `name` — the text is the point of this panel, so a readable card is
 *     rendered with the name the card file holds, not a prettified or truncated form;
 *   * its `epithet` and its `created_by` provenance, labelled by `errors.ts` (手动 / AI /
 *     数值推算) instead of the raw wire word;
 *   * whether it is bound to a being the world currently holds;
 *   * for an unreadable card: the reason, taken from `problem`, as a visible marker.
 *
 * An unreadable card is *not* hidden and *not* selectable. Hiding it would make a broken
 * artifact look like a world without cards; selecting it would give the detail view nothing
 * to show. So the row stays, marked, with the reason spelled out.
 */
import type { CharacterCardList, CharacterCardSummary } from './client';
import { createdByLabel, problemLabel } from './errors';

export interface CardListProps {
  readonly list: CharacterCardList;
  readonly selectedCardId: string | null;
  readonly onSelect: (cardId: string) => void;
  /**
   * Batch-export selection, when the panel offers one. The boxes live here rather
   * than in a second list so that what a batch exports is exactly the rows on
   * screen — one list, one selection.
   */
  readonly batch?: CardListBatchProps;
}

/** The checkbox state the batch block drives, handed down to the rows. */
export interface CardListBatchProps {
  /** Selected card ids, in the order they were ticked. */
  readonly selected: readonly string[];
  readonly onToggle: (cardId: string) => void;
  /** True while a batch runs: the boxes stop accepting changes. */
  readonly disabled: boolean;
}

export function CardList({ list, selectedCardId, onSelect, batch }: CardListProps) {
  return (
    <div className="cards__list" data-testid="cards-list">
      <p className="hint" data-testid="cards-list-summary">
        这个世界有 {list.total} 张角色卡，其中 {list.unreadable} 张读不出来。按 card_id
        升序排列。
      </p>
      <ol className="rows" data-testid="cards-rows">
        {list.cards.map((card) => (
          <CardRow
            key={card.card_id}
            card={card}
            selected={card.card_id === selectedCardId}
            onSelect={onSelect}
            batch={batch}
          />
        ))}
      </ol>
    </div>
  );
}

function CardRow({
  card,
  selected,
  onSelect,
  batch,
}: {
  readonly card: CharacterCardSummary;
  readonly selected: boolean;
  readonly onSelect: (cardId: string) => void;
  readonly batch?: CardListBatchProps;
}) {
  // An unreadable card is not offered for export: the host would have to read a
  // card file that does not parse, so ticking it could only produce a refusal.
  const tickable = card.readable && batch !== undefined && !batch.disabled;
  return (
    <li
      className="rows__item"
      data-testid={`cards-row-${card.card_id}`}
      data-readable={card.readable}
      data-selected={selected}
    >
      <div className="rows__head">
        <h3 className="rows__title">
          {card.readable ? card.name : `（读不出来）${card.card_id}`}
        </h3>
        {batch === undefined ? null : (
          <label
            className="rows__check"
            title={card.readable ? undefined : '这张卡读不出来，导出它只会被后端拒绝'}
          >
            <input
              type="checkbox"
              data-testid={`cards-batch-check-${card.card_id}`}
              checked={batch.selected.includes(card.card_id)}
              disabled={!tickable}
              onChange={() => batch.onToggle(card.card_id)}
            />
            批量导出这张
          </label>
        )}
        {card.readable ? null : (
          <span className="badge badge--warn" data-testid={`cards-unreadable-${card.card_id}`}>
            读不出来
          </span>
        )}
        {selected ? (
          <span className="badge" data-testid={`cards-selected-${card.card_id}`}>
            已选中
          </span>
        ) : null}
      </div>

      <p className="rows__meta">
        <span data-testid={`cards-provenance-${card.card_id}`}>
          创建来源：{createdByLabel(card.created_by)}
        </span>
        <span data-testid={`cards-epithet-${card.card_id}`}>
          称号/原型：{card.epithet ?? '（没有称号）'}
        </span>
        <span data-testid={`cards-bound-${card.card_id}`}>
          {card.being_bound ? '已绑定世界中的人物' : '未绑定人物'}
        </span>
      </p>

      {card.readable ? (
        <button
          type="button"
          className="button"
          data-testid={`cards-select-${card.card_id}`}
          onClick={() => onSelect(card.card_id)}
        >
          查看全文
        </button>
      ) : (
        <>
          <p className="hint" data-testid={`cards-problem-${card.card_id}`}>
            {problemLabel(card.problem)}
          </p>
          <p className="hint" data-testid={`cards-not-selectable-${card.card_id}`}>
            这一行没有可显示的文本：不显示空名字，也不猜它的内容。卡片文件坏了，世界存档没有。
          </p>
        </>
      )}
    </li>
  );
}