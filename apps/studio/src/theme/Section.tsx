import type { ReactNode } from 'react';

export interface SectionProps {
  /** 分组标题。驾驶舱里靠它把一屏内容切成可扫描的几段。 */
  readonly title: ReactNode;
  /** 标题右侧的短说明：这一段的数据来源或范围。 */
  readonly hint?: ReactNode;
  /** 标题右侧的操作组。 */
  readonly actions?: ReactNode;
  /** 标题层级，默认 3（面板内部的分组）。整页级分组用 2。 */
  readonly level?: 2 | 3;
  /** 是否在段首画一条细分隔线，默认 true。 */
  readonly divider?: boolean;
  readonly children: ReactNode;
  readonly className?: string;
  readonly testId?: string;
}

/**
 * 分组小节：细分隔线 + 一行标题 + 正文。
 *
 * 存在的理由是把「表单堆叠」变成「可扫描的分组」：分隔线用最弱的边框色，
 * 标题带一点字距，正文承接行距——层级靠留白和字号，而不是靠底色块。
 */
export function Section({
  title,
  hint,
  actions,
  level = 3,
  divider = true,
  children,
  className,
  testId,
}: SectionProps) {
  const classes = ['ds-section'];
  if (divider) {
    classes.push('ds-section--divider');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  const Heading = level === 2 ? 'h2' : 'h3';

  return (
    <section className={classes.join(' ')} data-testid={testId} data-level={level}>
      <header className="ds-section__head">
        <Heading className="ds-section__title">{title}</Heading>
        {hint !== undefined ? <p className="ds-section__hint">{hint}</p> : null}
        {actions !== undefined ? <div className="ds-section__actions">{actions}</div> : null}
      </header>
      <div className="ds-section__body">{children}</div>
    </section>
  );
}
