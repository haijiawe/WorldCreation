import type { ReactNode } from 'react';

export interface ErrorStateProps {
  /** 一句话说清发生了什么。不要只写「未知错误」。 */
  readonly title: string;
  /** 后端稳定错误码，原样显示（不翻译、不改大小写），供支持人员定位。 */
  readonly code: string;
  /** 后端给的可读消息，原样显示；它可以为空，但那时必须由 `recovery` 补上可执行动作。 */
  readonly message: string;
  /** 关联 id。空串表示后端没给，此时不渲染这一行，避免出现空白引用。 */
  readonly correlationId?: string;
  /** 下一步能做什么。不可重试的错误应在这里说清「不要原样重试」。 */
  readonly recovery?: ReactNode;
  /** 重试动作；不传就不渲染按钮（不可重试的错误必须不传）。 */
  readonly onRetry?: () => void;
  /** 重试按钮文案，默认「重试」。 */
  readonly retryLabel?: string;
  /**
   * 语气：`danger` 是真实失败（`role="alert"`），`warn` 是背压这类
   * 「世界仍在跑、只是跟不上」的信号（`role="status"`，不该用警报打断）。
   */
  readonly tone?: 'danger' | 'warn';
  readonly testId?: string;
  readonly className?: string;
}

/**
 * 错误/背压状态块。
 *
 * 它固定展示三样东西：错误码、消息、correlation id——这三样是支持人员唯一能对上
 * 同一条日志的线索，所以既不做折叠，也不做截断（`overflow-wrap: anywhere`）。
 *
 * 派生的 testid（仅当给了 `testId`）：
 * `${testId}-code`、`${testId}-message`、`${testId}-correlation`、`${testId}-retry`。
 * 派生只加不减：没有 testid 就不产生任何断言锚点。
 */
export function ErrorState({
  title,
  code,
  message,
  correlationId,
  recovery,
  onRetry,
  retryLabel = '重试',
  tone = 'danger',
  testId,
  className,
}: ErrorStateProps) {
  const classes = ['ds-state', tone === 'warn' ? 'ds-state--warn' : 'ds-state--danger'];
  if (className !== undefined && className !== '') {
    classes.push(className);
  }

  // 背压不是故障：它用 status 播报，不与真实失败抢 `alert` 的打断权。
  const isWarn = tone === 'warn';
  const usableCorrelation = correlationId !== undefined && correlationId.trim() !== '';

  return (
    <div
      className={classes.join(' ')}
      data-testid={testId}
      data-state={isWarn ? 'backpressure' : 'error'}
      role={isWarn ? 'status' : 'alert'}
      aria-live={isWarn ? 'polite' : undefined}
    >
      <h3 className="ds-state__title">{title}</h3>
      <p className="ds-state__line">
        <span className="ds-state__label">错误码</span>
        <code
          className="ds-state__code"
          data-testid={testId === undefined ? undefined : `${testId}-code`}
        >
          {code}
        </code>
      </p>
      <p
        className="ds-state__body"
        data-testid={testId === undefined ? undefined : `${testId}-message`}
      >
        {message}
      </p>
      {usableCorrelation ? (
        <p className="ds-state__line">
          <span className="ds-state__label">correlation id</span>
          <code
            className="ds-state__uuid"
            data-testid={testId === undefined ? undefined : `${testId}-correlation`}
          >
            {correlationId}
          </code>
        </p>
      ) : null}
      {recovery !== undefined ? <p className="ds-state__hint">{recovery}</p> : null}
      {onRetry !== undefined ? (
        <button
          type="button"
          className="button"
          data-testid={testId === undefined ? undefined : `${testId}-retry`}
          onClick={onRetry}
        >
          {retryLabel}
        </button>
      ) : null}
    </div>
  );
}
