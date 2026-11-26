import type { ReactNode } from 'react';

export interface ToolbarProps {
  /** 这组操作的可访问名（`role="toolbar"` 必须有名字）。 */
  readonly label: string;
  readonly children: ReactNode;
  /** 排列：靠左、靠右、两端对齐。默认 `start`。 */
  readonly align?: 'start' | 'end' | 'between';
  /** 是否允许换行，默认允许（窄面板里宁可换行也不横向溢出）。 */
  readonly wrap?: boolean;
  readonly className?: string;
  readonly testId?: string;
}

/**
 * 一行操作按钮。语义上是一组（`role="toolbar"`），而不是几个散落按钮：
 * 读屏会把它当作一个整体播报，键盘也能整组跳过一次。
 *
 * 它不接管按钮样式——按钮仍然用 `.button`，这样既有页面不必换皮。
 */
export function Toolbar({
  label,
  children,
  align = 'start',
  wrap = true,
  className,
  testId,
}: ToolbarProps) {
  const classes = ['ds-toolbar', `ds-toolbar--${align}`];
  if (wrap) {
    classes.push('ds-toolbar--wrap');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  return (
    <div className={classes.join(' ')} role="toolbar" aria-label={label} data-testid={testId}>
      {children}
    </div>
  );
}
