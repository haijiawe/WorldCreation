/**
 * 审批测试用的行与批次构造器。
 *
 * 这里的夹具是 wire 真能承载的行，而不是顺手凑的对象：`pending` 行
 * 没有 `decided_at` 也没有 `denial`，每个终态行都有 `decided_at`，且只有 `denied`
 * 行会带一个拒绝词。`parseApprovalRequest` 说明了这些规则，`createStubApprovalClient`
 * 在测试每次提供 `batch` 时重新应用它们，所以一版偏离了契约的夹具
 * 会在用到它的测试里失败，而不是悄悄通过。
 */
import type {
  ApprovalBatch,
  ApprovalDecision,
  ApprovalRequest,
  ApprovalState,
  DenialReason,
} from './client';

/** 队列接受的七个工具名，为便于阅读在 fixture 中重新声明一遍。 */
export const ECHO_TOOL = 'echo';

/*一条等待操作者的待决请求：没有决定、没有拒绝、没有权限。 */
export function pendingRow(overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  return {
    id: 1,
    tool: ECHO_TOOL,
    scope: 'one_shot',
    granted_at: 0,
    expires_at: 100,
    state: 'pending',
    decided_at: null,
    denial: null,
    note: 'agent 想调用 echo 一次，用来确认链路是通的',
    ...overrides,
  };
}

/*一条已批准的请求：队列在 tick 7 记录了“是”。 */
export function approvedRow(overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  return pendingRow({ id: 2, state: 'approved', decided_at: 7, ...overrides });
}

/*一条被拒绝的请求，并带有操作者拒绝时的原因词。 */
export function deniedRow(
  denial: DenialReason = 'approval_policy_forbidden',
  overrides: Partial<ApprovalRequest> = {},
): ApprovalRequest {
  return pendingRow({ id: 3, state: 'denied', decided_at: 8, denial, ...overrides });
}

/*一条由时钟关闭的请求：已经终态，但没有人裁决过它。 */
export function expiredRow(overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  return pendingRow({ id: 4, state: 'expired', decided_at: 9, ...overrides });
}

/*给定状态的一行，供遍历四种状态的测试使用。 */
export function rowOfState(state: ApprovalState): ApprovalRequest {
  switch (state) {
    case 'pending':
      return pendingRow();
    case 'approved':
      return approvedRow();
    case 'denied':
      return deniedRow();
    case 'expired':
      return expiredRow();
  }
}

/*一个计数器与其行数相符的批次，正如 `approval_list` 所保证的。 */
export function batch(overrides: Partial<ApprovalBatch> = {}): ApprovalBatch {
  const rows = overrides.rows ?? [pendingRow()];
  const total = overrides.total ?? rows.length;
  return {
    rows,
    total,
    pending: overrides.pending ?? rows.filter((row) => row.state === 'pending').length,
    audit_total: overrides.audit_total ?? Math.max(total, rows.length),
    truncated: overrides.truncated ?? rows.length < total,
  };
}

/*诚实的空队列：没有行，计数器也如实表明这一点。 */
export function emptyBatch(): ApprovalBatch {
  return { rows: [], total: 0, pending: 0, audit_total: 0, truncated: false };
}

/*来自 `approval_submit` / `approval_decide` 的决定回执。 */
export function decision(overrides: Partial<ApprovalDecision> = {}): ApprovalDecision {
  return {
    id: 1,
    state: 'pending',
    denial: null,
    total: 1,
    pending: 1,
    audit_total: 1,
    expired: 0,
    ...overrides,
  };
}
