/**
 * 审批队列的错误卡片（JOB-0061）。
 *
 * 与共享的 `FailureCard` 使用同一套视觉语言（`state-card`、`error-line`、
 * `error-line__code`），再加上这个面板需要、而共享卡片容不下的两样东西：
 * 原始的 `details.reason` 词，以及一句明说这 *并非* 空队列的话。
 *
 * 第二句话正是这张卡片存在的根本原因。`approval_list` 失败意味着
 * 宿主从未说过队列里有什么——所以队列很可能持有一个正等着
 * a human. Rendering that failure as "0 条待裁决" would let an operator conclude the agent is
 * 处于空闲，而事实上却被卡住。`-not-empty` 那一行由测试钉住
 * (`renders an unavailable store as a failure that says the queue could not be read`).
 */
import type { ApprovalFailure } from './errors';

export function ApprovalsError({
  failure,
  onReload,
  testId = 'approvals-error',
}: {
  failure: ApprovalFailure;
  onReload: () => void;
  testId?: string;
}) {
  const backpressure = failure.kind === 'backpressure';
  return (
    <section
      className={backpressure ? 'state-card state-card--warn' : 'state-card state-card--danger'}
      role={backpressure ? 'status' : 'alert'}
      data-testid={testId}
      data-kind={failure.kind}
      data-reason={failure.reason ?? ''}
    >
      <h3 data-testid={`${testId}-title`}>{failure.title}</h3>
      <p data-testid={`${testId}-explanation`}>{failure.explanation}</p>
      <p data-testid={`${testId}-recovery`}>{failure.recovery}</p>
      <p className="error-line">
        <span className="error-line__label">错误码</span>
        <code className="error-line__code" data-testid={`${testId}-code`}>
          {failure.code}
        </code>
      </p>
      <p className="error-line">
        <span className="error-line__label">details.reason</span>
        <code className="error-line__code" data-testid={`${testId}-reason`}>
          {failure.reason ?? '（未提供）'}
        </code>
      </p>
      {failure.correlationId.trim() === '' ? null : (
        <p className="error-line">
          <span className="error-line__label">correlation id</span>
          <code data-testid={`${testId}-correlation`}>{failure.correlationId}</code>
        </p>
      )}
      <p className="hint" data-testid={`${testId}-not-empty`}>
        这里显示的是<strong>读不出来</strong>，不是“队列是空的”：宿主没有回答队列里有什么，所以可能仍有请求在等待裁决。
      </p>
      {failure.retryable ? (
        <button type="button" className="button" data-testid={`${testId}-retry`} onClick={onReload}>
          重新读取队列
        </button>
      ) : (
        <p className="hint" data-testid={`${testId}-not-retryable`}>
          原样重试不会改变这个结果。
        </p>
      )}
    </section>
  );
}
