import type { ReactNode } from 'react';

/**
 * 面板语气。只表达「这块内容处于什么状态」，不用于装饰：
 * - `default`：正常内容；
 * - `accent`：当前被选中/正在活动的对象；
 * - `warn`：背压、部分失败、数据不完整；
 * - `danger`：真实失败、不可重试的错误。
 */
export type PanelTone = 'default' | 'accent' | 'warn' | 'danger';

export interface PanelProps {
  /** 面板标题。缺省时只渲染内容容器（用于包裹既有小节）。 */
  readonly title?: ReactNode;
  /** 标题右侧的短说明：单位、范围、数据来源。不承载状态。 */
  readonly hint?: ReactNode;
  /** 标题行右侧的操作组，通常是一个 `<Toolbar>`。 */
  readonly actions?: ReactNode;
  /** 语气，默认 `default`。`warn`/`danger` 只给真实异常。 */
  readonly tone?: PanelTone;
  /** 紧凑模式：内边距与标题间距各收一档，用于同屏多面板的驾驶舱页。 */
  readonly dense?: boolean;
  /** 追加类名，供调用方做局部布局（如 grid 定位）。 */
  readonly className?: string;
  /** 根节点 testid；标题行不加派生子 testid，避免与业务断言混淆。 */
  readonly testId?: string;
  /** 面板正文。 */
  readonly children: ReactNode;
}

/**
 * 通用面板：一层面板底色 + 细边框 + 可选的标题行。
 *
 * 标题行是「一行三段」：标题靠左、说明紧随其后、操作组推到最右。三者都缺省时
 * 不渲染标题行，因此它也能当纯粹的分组容器用。
 */
export function Panel({
  title,
  hint,
  actions,
  tone = 'default',
  dense = false,
  className,
  testId,
  children,
}: PanelProps) {
  const classes = ['panel', 'ds-panel', `ds-panel--${tone}`];
  if (dense) {
    classes.push('ds-panel--dense');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  const hasHead = title !== undefined || hint !== undefined || actions !== undefined;

  return (
    <section className={classes.join(' ')} data-testid={testId} data-tone={tone}>
      {hasHead ? (
        <header className="ds-panel__head">
          {title !== undefined ? <h2 className="ds-panel__title">{title}</h2> : null}
          {hint !== undefined ? <p className="ds-panel__hint">{hint}</p> : null}
          {actions !== undefined ? <div className="ds-panel__actions">{actions}</div> : null}
        </header>
      ) : null}
      <div className="ds-panel__body">{children}</div>
    </section>
  );
}
