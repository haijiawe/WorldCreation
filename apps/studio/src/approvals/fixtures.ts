/**
 * Row and batch builders for the approval tests.
 *
 * A fixture here is a row the wire could actually carry, not a convenient object: `pending` rows
 * have no `decided_at` and no `denial`, every terminal row has a `decided_at`, and only a `denied`
 * row carries a denial word. `parseApprovalRequest` states those rules, and `createStubApprovalClient`
 * re-applies them whenever a test serves a `batch`, so a fixture that drifted from the contract
 * fails in the test that used it rather than quietly passing.
 */
import type {
  ApprovalBatch,
  ApprovalDecision,
  ApprovalRequest,
  ApprovalState,
  DenialReason,
} from './client';

/** The seven tool names the queue accepts, re-declared for readability in fixtures. */
export const ECHO_TOOL = 'echo';

/** A pending request waiting for an operator: no decision, no denial, no permission. */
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

/** An approved request: the queue recorded "yes" at tick 7. */
export function approvedRow(overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  return pendingRow({ id: 2, state: 'approved', decided_at: 7, ...overrides });
}

/** A denied request, with the reason word the operator's refusal carries. */
export function deniedRow(
  denial: DenialReason = 'approval_policy_forbidden',
  overrides: Partial<ApprovalRequest> = {},
): ApprovalRequest {
  return pendingRow({ id: 3, state: 'denied', decided_at: 8, denial, ...overrides });
}

/** A request the clock closed: terminal, but nobody decided it. */
export function expiredRow(overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  return pendingRow({ id: 4, state: 'expired', decided_at: 9, ...overrides });
}

/** A row of the given state, for tests that iterate the four states. */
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

/** A batch whose counters agree with its rows, as `approval_list` guarantees. */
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

/** The honest empty queue: no rows, and the counters that say so. */
export function emptyBatch(): ApprovalBatch {
  return { rows: [], total: 0, pending: 0, audit_total: 0, truncated: false };
}

/** A decision receipt from `approval_submit` / `approval_decide`. */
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
