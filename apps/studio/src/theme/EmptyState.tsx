import type { ReactNode } from 'react';

export interface EmptyStateProps {
  /** 一句话说清「这里为什么是空的」。 */
  readonly title: string;
  /** 补充事实：查了什么、范围多大、来自哪个命令。 */
  readonly description?: ReactNode;
  /** 进一步说明「缺的是什么」，或空状态下的注意事项。 */
  readonly hint?: ReactNode;
  /** 唯一可做的恢复动作（例如「重新加载」）。空状态不放多个主操作。 */
  readonly action?: ReactNode;
  /** 紧凑模式：用于面板内部的小块空态。 */
  readonly compact?: boolean;
  readonly testId?: string;
  readonly className?: string;
}

/**
 * 空状态。它与「失败」是两个不同的事实：空是查询成功但没有数据，
 * 所以这里不允许出现错误码、也不使用危险色；文案必须说明数据来源。
 */
export function EmptyState({
  title,
  description,
  hint,
  action,
  compact = false,
  testId,
  className,
}: EmptyStateProps) {
  const classes = ['ds-state', 'ds-state--empty'];
  if (compact) {
    classes.push('ds-state--compact');
  }
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  return (
    <div className={classes.join(' ')} data-testid={testId} data-state="empty">
      <h3 className="ds-state__title">{title}</h3>
      {description !== undefined ? <p className="ds-state__body">{description}</p> : null}
      {hint !== undefined ? <p className="ds-state__hint">{hint}</p> : null}
      {action !== undefined ? <div className="ds-state__action">{action}</div> : null}
    </div>
  );
}
