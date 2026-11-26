/**
 * The panel's display vocabulary for the approval queue (JOB-0061).
 *
 * Every mapping here pairs a *wire word* with a Chinese gloss, and the wire word is always
 * printed alongside the gloss. That is deliberate: an operator reading a screenshot to an
 * engineer, or matching a row against `审批数据库`, needs the token the host actually stored —
 * a table of pure Chinese labels is unsearchable.
 *
 * Kept in its own module so the list, the decision controls and the submit form can share one
 * vocabulary instead of three drifting copies. This is copy, not logic; nothing here decides
 * anything about a decision's effect.
 */
import type { ApprovalState, DenialReason } from './client';
import { APPROVAL_REASON_LABELS } from './errors';

/**
 * The page sizes the operator can pick.
 *
 * 50 is the default (`DEFAULT_APPROVAL_LIMIT`); the host clamps anything above 1000, so the
 * largest option stays under that ceiling and the page never silently requests a number the host
 * rewrites.
 */
export const LIMIT_CHOICES = [10, 50, 200, 500] as const;

/** Short badge text per state. The wire word is printed beside it so a log line matches. */
export const STATE_COPY: Record<ApprovalState, string> = {
  pending: '待裁决',
  approved: '已批准',
  denied: '已拒绝',
  expired: '已过期',
};

/** Short gloss per denial reason; the wire word is always printed too. */
export const DENIAL_SHORT: Record<DenialReason, string> = {
  approval_operator_declined: '操作员拒绝',
  approval_policy_forbidden: '世界策略禁止',
  approval_out_of_scope: '超出授权范围',
  approval_risk_too_high: '风险过高',
  approval_budget_spent: '预算已用尽',
  approval_stale_world: '世界已不存在',
};

/** Scope words as `app-api` spells them, with a reading aid. */
export const SCOPE_COPY: Record<string, string> = {
  one_shot: '一次性（one_shot）',
  repeating: '可重复（repeating）',
};

/** A denial word with its short gloss, or the bare word when the vocabulary grew. */
export function denialLabel(word: string | null): string {
  if (word === null || word.trim() === '') {
    return '（宿主没有给出拒绝理由）';
  }
  const short = DENIAL_SHORT[word as DenialReason];
  if (short !== undefined) {
    return `${short}（${word}）`;
  }
  const label = APPROVAL_REASON_LABELS[word];
  return label === undefined ? word : `${label}（${word}）`;
}
