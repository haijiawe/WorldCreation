/**
 * **批量**：本次会话里每一次导入尝试的去向。
 *
 * 为什么要面板自己记这份列表：宿主一次 `import_world` 是原子的（失败就整体回滚），但用户
 * 在一次会话里可能连点几次，而每一次的成败、读的是哪个目录，只有面板观察得到。它**不是**
 * 世界状态，也不跨会话保存 —— 刷新页面就没了，这是它该有的寿命。
 *
 * 「一次都没有尝试」与「读不出历史」也是两件事：本列表由面板自己累积，永远不会读失败，
 * 所以空态可以直接说「还没有尝试过」，而不是含糊地留白。
 */
export interface ImportAttempt {
  readonly id: number;
  readonly source: string;
  readonly status: 'running' | 'done' | 'failed';
  readonly detail: string | null;
}

export const ATTEMPT_LABEL: Record<ImportAttempt['status'], string> = {
  running: '进行中',
  done: '已完成',
  failed: '失败',
};

export interface ImportAttemptsProps {
  readonly attempts: readonly ImportAttempt[];
}

export function ImportAttempts({ attempts }: ImportAttemptsProps) {
  return (
    <div className="transfer-attempts" data-testid="world-import-items">
      <p className="transfer-attempts__title">本次会话的导入尝试（最新的在最后）</p>
      {attempts.length === 0 ? (
        <p className="transfer-attempts__empty" data-testid="world-import-items-empty">
          这次会话还没有尝试过导入。这是「还没试」，不是「读不出来」——
          这份列表由面板自己累积，不来自宿主，所以它不会读取失败。
        </p>
      ) : (
        <ul className="transfer-attempts__list">
          {attempts.map((attempt, index) => (
            <li
              className="transfer-attempts__item"
              key={attempt.id}
              data-testid={`world-import-item-${index}`}
            >
              <span
                className={`transfer-attempts__status transfer-attempts__status--${attempt.status}`}
                data-testid={`world-import-item-${index}-status`}
              >
                {ATTEMPT_LABEL[attempt.status]}
              </span>
              <code className="transfer-attempts__source" title={attempt.source}>
                {attempt.source}
              </code>
              {attempt.detail === null ? null : (
                <span
                  className="transfer-attempts__detail"
                  data-testid={`world-import-item-${index}-detail`}
                >
                  {attempt.detail}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
