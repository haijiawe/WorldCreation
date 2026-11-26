import type { ReactNode } from 'react';

/**
 * 徽标语气。颜色永远不是唯一信号：调用方必须让文字本身说明状态
 * （例如「已启用」「待裁决」「失败」），色相只是冗余强调。
 */
export type BadgeVariant = 'neutral' | 'accent' | 'warn' | 'danger' | 'ok' | 'quiet';

export interface BadgeProps {
  /** 徽标文字。要能独立读懂，不依赖颜色。 */
  readonly children: ReactNode;
  /** 语气，默认 `neutral`。 */
  readonly variant?: BadgeVariant;
  /** 等宽字体：用于计数、id、tick 这类需要对齐的值。 */
  readonly mono?: boolean;
  /** 悬停说明。缺数据时应写清「缺什么」，而不是留空。 */
  readonly title?: string;
  readonly testId?: string;
  readonly className?: string;
}

/**
 * 一行字的胶囊徽标。用于状态、计数与短标签；不用于长句，也不作为按钮使用
 * （可交互项请用 `<button className="button">`）。
 */
export function Badge({
  children,
  variant = 'neutral',
  mono = false,
  title,
  testId,
  className,
}: BadgeProps) {
  const classes = ['badge', 'ds-badge', `ds-badge--${variant}`];
  if (mono) {
    classes.push('ds-badge--mono');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  return (
    <span className={classes.join(' ')} data-testid={testId} data-variant={variant} title={title}>
      {children}
    </span>
  );
}
