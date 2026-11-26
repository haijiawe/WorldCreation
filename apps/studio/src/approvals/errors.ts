/**
 * Turns an approval rejection into the one sentence the panel shows, and keeps the frozen reason
 * word beside it.
 *
 * # Why the reason word is a first-class field
 *
 * Three of the failure modes this panel must never confuse are only distinguishable by
 * `details.reason`:
 *
 *   * `AGENT_STORE_UNAVAILABLE` — `数据目录下 agent 子目录里的审批数据库` cannot be opened at all;
 *   * `AGENT_STORE_INCONSISTENT` — it opens but its rows do not replay into the queue they claim
 *     to describe;
 *   * `approval_queue_not_found` — the queue is fine, this id is not in it.
 *
 * All three are `INTERNAL` or `INVALID_ARGUMENT` on the wire, so the code alone cannot tell them
 * apart, and "no rows" is the wrong rendering for every one of them. The reason word is therefore
 * carried through to the panel (`ApprovalFailure.reason`) instead of being folded into prose,
 * where it could not be matched against a log line.
 *
 * Everything else falls back to the shared projection catalog: `ErrorCode` is a frozen ten-value
 * set and no reason here invents an eleventh.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { ApprovalDecodeError, ApprovalRequestError } from './client';

/**
 * A projection failure plus the wire reason word that produced it.
 *
 * `reason` is `null` when the rejection carried none — not `''`, so a panel can tell "the host did
 * not say why" from "the host said nothing meaningful". It is additive: an `ApprovalFailure` is
 * still a `ProjectionFailure`, so the shared `FailureCard` renders it unchanged.
 */
export interface ApprovalFailure extends ProjectionFailure {
  readonly reason: string | null;
}

/** The stable words this panel treats specially, spelled once. */
export const REASON_AGENT_STORE_UNAVAILABLE = 'AGENT_STORE_UNAVAILABLE';
export const REASON_AGENT_STORE_INCONSISTENT = 'AGENT_STORE_INCONSISTENT';
export const REASON_QUEUE_NOT_FOUND = 'approval_queue_not_found';
export const REASON_QUEUE_ALREADY_DECIDED = 'approval_queue_already_decided';
export const REASON_QUEUE_FULL = 'approval_queue_full';
export const REASON_QUEUE_TEXT_TOO_LONG = 'approval_queue_text_too_long';
export const REASON_QUEUE_EXPIRED = 'approval_queue_expired';
export const REASON_QUEUE_AUDIT_FULL = 'approval_queue_audit_full';
export const REASON_QUEUE_MISSING_REASON = 'approval_queue_missing_reason';
export const REASON_QUEUE_UNEXPECTED_REASON = 'approval_queue_unexpected_reason';
export const REASON_UNKNOWN_TOOL = 'unknown-tool';
export const REASON_UNKNOWN_SCOPE = 'unknown-scope';
export const REASON_EMPTY_WINDOW = 'empty-window';
export const REASON_UNKNOWN_DECISION = 'unknown-decision';
export const REASON_UNKNOWN_DENIAL_REASON = 'unknown-denial-reason';

/**
 * One Chinese line per frozen reason word.
 *
 * Kept as a table rather than a `switch` for the same reason `cards/errors.ts` keeps
 * `CARD_PROBLEM_LABELS`: a reader can check the whole closed vocabulary at once, and the panel's
 * detail line can print "the word + its line" without a second lookup. The two store reasons are
 * *not* in here — they get their own entries in `explainApprovalError`, because their remedy is
 * different in kind.
 */
export const APPROVAL_REASON_LABELS: Readonly<Record<string, string>> = Object.freeze({
  [REASON_QUEUE_NOT_FOUND]:
    '队列里没有这条请求：id 不存在，或者数据库被重建过而没有保留它。这不是“任何权限已撤销”，只是“这条记录不在这里”。',
  [REASON_QUEUE_ALREADY_DECIDED]:
    '这条请求已经裁决过了：只有 pending 的请求能被裁决。页面上的状态可能落后于数据库，重新读取队列即可看到真实状态。',
  [REASON_QUEUE_FULL]:
    '队列里已经有 256 条待裁决请求：这是容量上限，不是非法操作。等有请求被裁决后再提交。',
  [REASON_QUEUE_TEXT_TOO_LONG]: '请求说明超过 512 字节（按 UTF-8 计算，一个中文字通常 3 字节）。',
  [REASON_QUEUE_EXPIRED]:
    '这条请求的窗口在裁决之前就关闭了：它已经变成 expired，不能再被批准。任何“批准”都不会生效——过期是终态。',
  [REASON_QUEUE_AUDIT_FULL]:
    '审计日志已满（1024 条）：这次操作没有写入，队列也没有改变。宿主宁可拒绝，也不丢掉一条历史记录。',
  [REASON_QUEUE_MISSING_REASON]: '拒绝必须给出理由：六种原因词之一，宿主不接受空理由。',
  [REASON_QUEUE_UNEXPECTED_REASON]: '批准不能携带拒绝理由：这两个字段自相矛盾，宿主会拒绝整个请求。',
  [REASON_UNKNOWN_TOOL]: '工具名不在冻结的七个名字里（echo / spawn_entity / content_generation / continuity_check / research_assistant / frontend_tools / fetch_url）。',
  [REASON_UNKNOWN_SCOPE]: 'scope 不是 one_shot / repeating 之一。',
  [REASON_EMPTY_WINDOW]: '审批窗口是空的：expires_at 必须晚于 granted_at。',
  [REASON_UNKNOWN_DECISION]: '裁决词不是 approve / deny 之一。',
  [REASON_UNKNOWN_DENIAL_REASON]: '拒绝理由不在冻结的六种原因里。',
});

/**
 * Reads `details.reason` from whatever the platform rejected with.
 *
 * Three shapes reach the UI on this transport (the same three `toTypedApiError` handles): the
 * serialized `ApiError` object, a stringified JSON payload, and an `Error` whose message is that
 * JSON. `details` is opaque JSON, so this is the only place that looks inside it.
 */
export function readApprovalReason(value: unknown): string | null {
  const record =
    typeof value === 'string'
      ? fromJson(value)
      : value instanceof Error
        ? fromJson(value.message)
        : typeof value === 'object' && value !== null
          ? (value as Record<string, unknown>)
          : null;
  if (record === null) {
    return null;
  }
  const details = record['details'];
  if (typeof details !== 'object' || details === null || Array.isArray(details)) {
    return null;
  }
  const reason = (details as Record<string, unknown>)['reason'];
  return typeof reason === 'string' && reason.trim() !== '' ? reason : null;
}

/** The typed message of a rejection, for the detail line. */
export function approvalMessageOf(value: unknown): string {
  if (value instanceof Error) {
    return value.message;
  }
  if (typeof value === 'string') {
    return value;
  }
  if (typeof value === 'object' && value !== null) {
    const message = (value as Record<string, unknown>)['message'];
    if (typeof message === 'string') {
      return message;
    }
  }
  return '';
}

/** The correlation id of a rejection, or `''` when the payload carries none. */
export function approvalCorrelationOf(value: unknown): string {
  const record =
    typeof value === 'string'
      ? fromJson(value)
      : value instanceof Error
        ? fromJson(value.message)
        : typeof value === 'object' && value !== null
          ? (value as Record<string, unknown>)
          : null;
  if (record === null) {
    return '';
  }
  const correlationId = record['correlation_id'];
  return typeof correlationId === 'string' ? correlationId : '';
}

/**
 * Maps any rejection from `ApprovalClient` to the copy the panel renders.
 *
 * Order is deliberate and load-bearing:
 *
 *   1. the client's own refusals (they never reach the host and carry no correlation id);
 *   2. a decode failure — the payload contradicted itself, which is *not* an empty queue;
 *   3. the two store reasons, which must never render as "nothing to approve";
 *   4. the rest of the frozen reason vocabulary, via `APPROVAL_REASON_LABELS`;
 *   5. the shared projection catalog for anything else.
 */
export function explainApprovalError(value: unknown): ApprovalFailure {
  if (value instanceof ApprovalRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '这个审批请求还发不出去（参数）',
      explanation: `请求在离开页面之前就被拒绝了：${value.message}。同样的输入原样重试不会成功。`,
      recovery: '按提示改表单；这一行会一直显示，直到改对为止，不需要重新读取队列。',
      retryable: false,
      correlationId: '',
      reason: null,
    };
  }

  if (value instanceof ApprovalDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '审批数据与冻结的契约不一致',
      explanation:
        '宿主返回的审批数据与页面声明的形状不符：字段缺失、类型错误、状态与裁决字段自相矛盾，或者“入队”被回答成了已批准。页面拒绝渲染它——把这条当成已裁决，就等于凭空发放权限。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端类型对齐；在此之前不要据此认为任何请求已获批准。',
      retryable: false,
      correlationId: '',
      reason: null,
    };
  }

  const reason = readApprovalReason(value);

  if (reason === REASON_AGENT_STORE_UNAVAILABLE) {
    return {
      kind: 'retryable',
      code: ErrorCode.Internal,
      detail: approvalMessageOf(value),
      title: '审批数据库打不开（AGENT_STORE_UNAVAILABLE）',
      explanation:
        '宿主无法打开 数据目录下 agent 子目录里的审批数据库：文件可能被占用、内容损坏、schema 不对，或者根本不是这个世界存储写的文件。队列的真实内容此刻无从得知——所以这里显示的是“读不出来”，不是“没有待裁决的请求”。',
      recovery:
        '先重试一次（文件可能只是被短暂占用）；仍然失败时检查数据目录下 agent 子目录里的审批数据库 是否可读。删除或替换该文件会让已经记录的裁决历史消失，不要在没有备份的情况下这样做。',
      retryable: true,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  if (reason === REASON_AGENT_STORE_INCONSISTENT) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: approvalMessageOf(value),
      title: '审批数据库与队列对不上（AGENT_STORE_INCONSISTENT）',
      explanation:
        '数据库能打开，但里面的行重放不回同一个队列：id 与重放顺序不符，或者某一行的状态与它的裁决记录自相矛盾。宿主拒绝在这种状态上继续作答，页面也不会把任何一行当成可信的裁决结果。',
      recovery:
        '这是数据损坏，不是瞬时故障：先备份 数据目录下 agent 子目录里的审批数据库 再报告。修复前不要在该文件上继续做审批，也不要手工编辑它的行。',
      retryable: false,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  if (reason === REASON_QUEUE_NOT_FOUND) {
    return {
      // `retryable` and `kind` must agree: this one is recoverable by re-reading the queue and
      // picking a row that still exists, so it is a retryable card, not a dead end.
      kind: 'retryable',
      code: ErrorCode.InvalidArgument,
      detail: approvalMessageOf(value),
      title: '队列里没有这条请求（approval_queue_not_found）',
      explanation:
        '裁决指向的 id 不在队列里：它可能从未存在，或者队列是按另一个数据库重建的。宿主没有改动任何状态——没有记录被批准，也没有记录被拒绝。',
      recovery: '重新读取队列，从列表里点选仍然存在的待裁决请求，而不是沿用旧的 id。',
      retryable: true,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  if (reason === REASON_QUEUE_FULL) {
    // `approval_queue_full` is the one reason the host maps to BACKPRESSURE rather than
    // INVALID_ARGUMENT: it is a load signal, not a malformed request, and presenting it as an
    // error would tell the operator to fix something that is not wrong.
    return {
      kind: 'backpressure',
      code: ErrorCode.Backpressure,
      detail: approvalMessageOf(value),
      title: '审批队列满了（BACKPRESSURE）',
      explanation:
        '已经有 256 条请求在等待裁决。这是容量保护，不是请求写错了：宿主不会为了收下新的请求而丢掉旧的。',
      recovery: '先裁决几条积压的请求，再提交新的；提交的内容不需要修改。',
      retryable: true,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  if (reason === REASON_QUEUE_EXPIRED) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: approvalMessageOf(value),
      title: '窗口已关闭，这条不能再批准（approval_queue_expired）',
      explanation:
        '裁决的时刻已经越过了审批窗口的右端：请求已变成 expired，这是终态。批准一个已经死掉的窗口，等于发放一份无效的权限，所以宿主直接拒绝。',
      recovery: '重新读取队列确认它显示为“已过期”；如果确实需要这次调用，请重新提交一条窗口仍然开着的请求。',
      retryable: false,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  const label = reason === null ? undefined : APPROVAL_REASON_LABELS[reason];
  if (reason !== null && label !== undefined) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: approvalMessageOf(value),
      title: `审批被拒绝（${reason}）`,
      explanation: label,
      recovery: '按这条改请求后重试。同一条请求被拒绝两次不会产生两条审计记录之外的效果。',
      retryable: false,
      correlationId: approvalCorrelationOf(value),
      reason,
    };
  }

  const fallback = explainProjectionError(value);
  return { ...fallback, reason };
}

function fromJson(raw: string): Record<string, unknown> | null {
  const trimmed = raw.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
  } catch {
    // Not JSON after all; the caller's plain-text handling takes over.
  }
  return null;
}
