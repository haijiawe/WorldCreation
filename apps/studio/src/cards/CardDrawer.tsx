/**
 * The detail drawer: the right-hand half of the gallery (本轮：画廊 + 详情抽屉).
 *
 * Why a drawer and not a second page: the gallery is where a reader compares cards, so opening one
 * must not hide the others. The drawer therefore sits beside the list, keeps the selection visible,
 * and can be collapsed back to the list without a navigation.
 *
 * What this component owns, and what it does not: it owns *open/closed* and the chrome (heading,
 * collapse control, the sentence that says the drawer is closed). The card's text belongs to
 * `CardDetail`, so this file never renders a field of its own — a second place that printed `name`
 * would be a second place that could disagree with the verbatim rule in `CardDetail.tsx`.
 *
 * Closing is not "clearing a hint": the panel maps `open === false` to a `null` selection, which is
 * what makes the detail read go back to `idle` instead of leaving one card's text under the heading
 * of another.
 */
import type { ReactNode } from 'react';

import './cards.css';

export interface CardDrawerProps {
  /** True when a card is selected; the drawer is the visual form of that selection. */
  readonly open: boolean;
  /** Collapses the drawer. The panel clears the selection here, so the detail read goes idle. */
  readonly onClose: () => void;
  /** The card body — always `CardDetail`, which owns its own five states. */
  readonly children: ReactNode;
}

export function CardDrawer({ open, onClose, children }: CardDrawerProps) {
  return (
    <aside
      className={open ? 'cards__drawer cards__drawer--open' : 'cards__drawer'}
      data-testid="cards-drawer"
      data-open={open ? 'true' : 'false'}
      aria-labelledby="cards-drawer-title"
    >
      <header className="cards__drawer-head">
        <h3 id="cards-drawer-title">卡片详情</h3>
        <button
          type="button"
          className="cards__drawer-close"
          data-testid="cards-drawer-close"
          onClick={onClose}
          // Disabled rather than hidden: a control that disappears is a control whose absence has
          // to be explained. Disabled with the hint below says what closed means.
          disabled={!open}
          aria-label="收起卡片详情"
        >
          收起
        </button>
      </header>

      <p className="hint" data-testid="cards-drawer-hint">
        {open
          ? '抽屉开着：显示左边选中那张卡的全部字段。'
          : '抽屉关着：在左边点「查看全文」打开它，收起后列表还在原处。'}
      </p>

      <div className="cards__drawer-body">{children}</div>
    </aside>
  );
}
