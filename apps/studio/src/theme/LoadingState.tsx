import type { ReactNode } from 'react';

export interface LoadingStateProps {
  /** 正在做什么，例如「正在读取应用信息…」。 */
  readonly title?: string;
  /** 补充说明：调用的是哪条命令、大概要多久、可不可以离开。 */
  readonly hint?: ReactNode;
  /** 紧凑模式：用于面板内部的小块加载提示。 */
  readonly compact?: boolean;
  readonly testId?: string;
  readonly className?: string;
}

/**
 * 加载状态。文案必须说清「在读什么」，不写「加载中」三个字了事：
 * 用户需要知道这条 IPC 读的是哪个范围的数据，才能判断该不该等。
 *
 * `aria-live="polite"` + `role="status"`：读屏会在空闲时播报，不打断当前输入。
 */
export function LoadingState({
  title = '正在读取…',
  hint,
  compact = false,
  testId,
  className,
}: LoadingStateProps) {
  const classes = ['ds-state', 'ds-state--loading'];
  if (compact) {
    classes.push('ds-state--compact');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  return (
    <div
      className={classes.join(' ')}
      data-testid={testId}
      data-state="loading"
      role="status"
      aria-live="polite"
    >
      <h3 className="ds-state__title">{title}</h3>
      {hint !== undefined ? <p className="ds-state__hint">{hint}</p> : null}
    </div>
  );
}
