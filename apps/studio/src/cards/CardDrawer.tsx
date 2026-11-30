/**
 * The detail drawer: the right-hand half of the gallery (本轮：画廊 + 详情抽屉).
 *
 * 为什么用抽屉而不是第二页：卡片库里读者要对卡片做比较，所以打开一张
 * 不能把其余的藏起来。因此抽屉就放在列表旁边，保持选中项可见，
 * 并且能就地收起回到列表，不必跳转页面。
 *
 * 本组件负责什么、不负责什么：它负责*开/关*与外壳（标题、
 * 收起控件、说明抽屉已关闭的那句话）。卡片正文属于
 * `CardDetail`，所以本文件从不自行渲染任何字段 —— 再多一处打印 `name`
 * 就会再多一处可能与 `CardDetail.tsx` 里逐字照搬的规则相冲突的地方。
 *
 * 关闭不是“清掉一个提示”：面板把 `open === false` 映射为 `null` 选中项，
 * 这才让详情读取回到 `idle`，而不会把某张卡片的正文留在标题下面。
 * 另一个的。
 */
import type { ReactNode } from 'react';

import './cards.css';

export interface CardDrawerProps {
  /** 选中卡片时为 true；抽屉就是这一选中状态的视觉形态。 */
  readonly open: boolean;
  /*收起抽屉。面板在此清空选中项，于是详情读取回到 idle。 */
  readonly onClose: () => void;
  /*卡片主体 —— 始终是 `CardDetail`，它自己拥有五种状态。 */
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
          // 设为禁用而不是隐藏：消失的控件，其缺席还得另行解释。
          // 禁用并配上下方提示，才能说明“已关闭”是什么意思。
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
