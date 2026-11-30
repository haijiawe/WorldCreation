/**
 * 卡片列表：世界持有的每个卡片目录一行（JOB-0027，CAP-079）。
 *
 * 一行展示什么，以及为什么：
 *
 *   * 卡片自身的 `name`——文本才是本面板的要点，所以可读的卡片
 *     以其卡片文件里的名字渲染，而不是美化过或截断的形式；
 *   * its `epithet` and its `created_by` provenance, labelled by `errors.ts` (手动 / AI /
 *     数值推算) instead of the raw wire word;
 *   * 它是否绑定到世界当前持有的一个 being；
 *   * 对不可读的卡片：原因取自 `problem`，作为一个可见标记。
 *
 * 不可读的卡片*不*隐藏、也*不*可选。隐藏它会让一个损坏的
 * 产物看起来像没有卡片的世界；选中它又会让详情视图没有
 * 可展示的东西。所以这一行保留、带标记，并把原因写明。
 */
import type { CharacterCardList, CharacterCardSummary } from './client';
import { createdByLabel, problemLabel } from './errors';

export interface CardListProps {
  readonly list: CharacterCardList;
  readonly selectedCardId: string | null;
  readonly onSelect: (cardId: string) => void;
  /**
   * 批量导出的选择，在面板提供它时。勾选框放在这里而不是
   * 第二份列表里，这样一次批量导出的就恰好是屏幕上的
   * 那些行——一份列表，一份选择。
   */
  readonly batch?: CardListBatchProps;
}

/** 批量区块驱动的复选框状态，向下传给各行。 */
export interface CardListBatchProps {
  /*已选中的卡片 id，按被勾选的顺序。 */
  readonly selected: readonly string[];
  readonly onToggle: (cardId: string) => void;
  /*批量运行期间为 true：勾选框不再接受改动。 */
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
  // 不可读的卡片不提供导出：宿主将不得不读一个
  // 无法解析的卡片文件，所以勾选它只会换来一次拒绝。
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