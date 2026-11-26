/**
 * 已决审计区：只放终态行（approved / denied / expired），按裁决时间倒序。
 *
 * 审计要回答三个问题，所以每行都显式给出三件事，而不是把它们搅在一句话里：
 * 谁裁决的（裁决人）、什么时候裁决的（tick）、为什么（拒绝理由词）。
 *
 * `expired` 行的裁决人是「时钟」而不是操作员——这是这一区最重要的一条区分：
 * 窗口关闭是宿主按逻辑时间判的，没有任何人拒绝过它，把两者混为一谈会让操作员以为
 * 自己（或同事）拒绝过一条其实没人看过的请求。
 */
import type { ApprovalRequest } from './client';
import { SCOPE_COPY, STATE_COPY, denialLabel } from './copy';
import { WINDOW_FILTER_LABELS, windowPhaseOf } from './filters';

function scopeLabel(scope: string): string {
  return (SCOPE_COPY as Readonly<Record<string, string>>)[scope] ?? `未知 scope（${scope}）`;
}

/** 裁决行的主体文字：终态 + 裁决 tick。 */
function decisionLine(row: ApprovalRequest): string {
  if (row.state === 'approved') return `已批准 · 裁决于 tick ${row.decided_at ?? 0}`;
  if (row.state === 'denied') return `已拒绝 · 裁决于 tick ${row.decided_at ?? 0}`;
  return `窗口已关闭 · 在 tick ${row.decided_at ?? 0} 被标记为过期`;
}

/** 谁裁决的。expired 没有操作员参与。 */
function deciderLine(row: ApprovalRequest): string {
  if (row.state === 'expired') {
    return '裁决人：时钟（窗口关闭；没有操作员参与过这条请求）';
  }
  return '裁决人：本机操作员（宿主未在 DTO 里记录操作员 id）';
}

export interface ApprovalsAuditZoneProps {
  /** 已筛选、已按裁决时间倒序的终态行。 */
  readonly rows: readonly ApprovalRequest[];
  /** 宿主回答的审计总数（`audit_total`），用于说明「这里只是其中一页」。 */
  readonly auditTotal: number;
  /** 时间窗参照 tick（与裁决 tick 同源）。 */
  readonly tick: number;
}

export function ApprovalsAuditZone({ rows, auditTotal, tick }: ApprovalsAuditZoneProps) {
  return (
    <section className="apx__zone" data-testid="approvals-audit-zone" aria-label="已决审计">
      <header className="apx__zone-head">
        <h3>
          已决审计 <span className="apx__count" data-testid="approvals-audit-count">{rows.length}</span>
        </h3>
        <p className="hint" data-testid="approvals-audit-note">
          按裁决时间倒序（同 tick 按 id 倒序）。宿主报告审计总数 {auditTotal} 条，这里只能列出本页读到的
          其中一部分——没有列出的行不代表没发生过。
        </p>
      </header>
      {rows.length === 0 ? (
        <p className="hint" data-testid="approvals-audit-empty">
          当前筛选下没有已决记录。已经裁决过的请求会出现在这里，而不是留在待批队列里。
        </p>
      ) : (
        <ul className="apx__rows apx__rows--audit" data-testid="approvals-audit-rows">
          {rows.map((row) => (
            <li
              key={row.id}
              className="apx__row apx__row--audit"
              data-testid={`approvals-row-${row.id}`}
              data-state={row.state}
              data-granted={row.state === 'approved' ? 'true' : 'false'}
              data-decided-at={row.decided_at ?? 0}
            >
              <div className="apx__row-head">
                <span className="apx__tag" data-testid={`approvals-row-${row.id}-state`}>
                  {STATE_COPY[row.state]}
                </span>
                <code data-testid={`approvals-row-${row.id}-id`}>#{row.id}</code>
                <span data-testid={`approvals-row-${row.id}-tool`}>{row.tool}</span>
                <span data-testid={`approvals-row-${row.id}-scope`}>{scopeLabel(row.scope)}</span>
                <span className="hint" data-testid={`approvals-row-${row.id}-window`}>
                  窗口 tick {row.granted_at} → {row.expires_at}（
                  {WINDOW_FILTER_LABELS[windowPhaseOf(row, tick)]}）
                </span>
              </div>
              <p className="apx__note" data-testid={`approvals-row-${row.id}-note`}>
                {row.note}
              </p>
              <p data-testid={`approvals-row-${row.id}-decision`}>{decisionLine(row)}</p>
              <p className="hint" data-testid={`approvals-row-${row.id}-decided-at`}>
                裁决 tick：{row.decided_at ?? 0}
              </p>
              <p className="hint" data-testid={`approvals-row-${row.id}-decider`}>
                {deciderLine(row)}
              </p>
              {row.state === 'denied' ? (
                <p className="hint" data-testid={`approvals-row-${row.id}-denial`}>
                  拒绝理由：{denialLabel(row.denial)}
                </p>
              ) : null}
              {row.state === 'approved' ? (
                <p className="hint" data-testid={`approvals-row-${row.id}-grant-scope`}>
                  已产生一条 granted_approval（scope 决定它能用几次）。有权限不等于已经执行：这个面板看不到
                  那次调用是否发生。
                </p>
              ) : null}
              {row.state === 'approved' ? (
                <p className="hint" data-testid={`approvals-row-${row.id}-approval-reason`}>
                  批准理由：没有这一项。宿主只为拒绝记录理由词（闭集六个），批准只要求一个操作员动作——
                  把批准也编一句话出来，就等于替宿主发明了一条它没有记录的事实。
                </p>
              ) : null}
              {row.state === 'expired' ? (
                <p className="hint" data-testid={`approvals-row-${row.id}-expired-note`}>
                  没有产生权限：宿主按逻辑时间由时钟关闭了窗口，不是操作员拒绝的。
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
