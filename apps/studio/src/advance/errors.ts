/**
 * Turning an `advance_world` rejection into one honest line.
 *
 * # What is *not* an error here
 *
 * A short advance is not a failure. `advance_world` stops at its deadline and still answers with
 * a report whose `to_tick` is below the requested target; that is a fact about how long the ticks
 * took, and the panel says "ran N of M" rather than routing it into this file. Treating it as an
 * error would invite a retry that advances the world again, which is the opposite of what a user
 * who just waited 20 seconds wants.
 *
 * # The failures that do reach it
 *
 * `crates/app-api/src/advance.rs` produces these shapes:
 *
 *   * `ticks == 0` — `ErrorCode::InvalidArgument`, `details.reason = advance_zero_ticks`;
 *   * `ticks > ADVANCE_MAX_TICKS` — `ErrorCode::InvalidArgument`,
 *     `details.reason = advance_too_many_ticks`, plus `details.max_ticks` and
 *     `details.requested_ticks`;
 *   * no world named and none open — `ErrorCode::InvalidArgument` with no reason, which falls
 *     through to the shared catalog;
 *   * a tick failed to apply — `ErrorCode::Internal` with no reason;
 *   * the ticks ran but the save that would keep them failed — `ErrorCode::Internal` with no
 *     reason. This is the one the panel must not soften: the world in memory moved and the disk
 *     did not.
 *   * the session thread did not answer — `ErrorCode::Internal` from the workspace's bounded wait.
 *
 * The two reasoned refusals are the only ones this panel can explain better than the catalog,
 * because the catalog has no entry for "you asked for too many ticks at once".
 */
import { ErrorCode } from '@worldcreation/contracts';

import {
  explainProjectionError,
  type ProjectionFailure,
} from '../projection/errors';
import {
  AdvanceDecodeError,
  AdvanceRequestError,
  REASON_ADVANCE_NOTHING_TO_DO,
  REASON_ADVANCE_TOO_MANY_TICKS,
} from './client';

/** A rejection explained for this panel, carrying the raw reason word when there was one. */
export interface AdvanceFailure extends ProjectionFailure {
  /** `details.reason` exactly as the host spelled it, or null when it sent none. */
  readonly reason: string | null;
}

/** Parse a JSON string without throwing; `null` when it is not an object. */
function fromJson(text: string): Record<string, unknown> | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)) {
      return parsed as Record<string, unknown>;
    }
    return null;
  } catch {
    return null;
  }
}

/** The `details` object of a rejection, when it carried one. */
function detailsOf(value: unknown): Record<string, unknown> | null {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    const details = parsed?.['details'];
    return typeof details === 'object' && details !== null && !Array.isArray(details)
      ? (details as Record<string, unknown>)
      : null;
  }
  if (value instanceof Error) {
    return detailsOf(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    const details = (value as Record<string, unknown>)['details'];
    return typeof details === 'object' && details !== null && !Array.isArray(details)
      ? (details as Record<string, unknown>)
      : null;
  }
  return null;
}

/** `record.details.reason` when it is a non-blank string. */
function reasonOfRecord(record: Record<string, unknown>): string | null {
  const details = detailsOf(record);
  const reason = details?.['reason'];
  if (typeof reason !== 'string' || reason.trim() === '') {
    return null;
  }
  return reason.trim();
}

/**
 * The reason word from any shape a `tauri::command` rejection arrives in: a bare string, a
 * JSON-encoded string, an `Error` whose message is one of those, or an already-decoded object.
 */
export function readAdvanceReason(value: unknown): string | null {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    return parsed === null ? null : reasonOfRecord(parsed);
  }
  if (value instanceof Error) {
    return readAdvanceReason(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    return reasonOfRecord(value as Record<string, unknown>);
  }
  return null;
}

/**
 * `details.max_ticks` from a too-many-ticks refusal, or null.
 *
 * Read from the rejection rather than hard-coded so the sentence below quotes the budget the host
 * actually enforced, even if `ADVANCE_MAX_TICKS` ever changes on one side before the other.
 */
export function readAdvanceLimit(value: unknown): number | null {
  const max = detailsOf(value)?.['max_ticks'];
  if (typeof max !== 'number' || !Number.isSafeInteger(max) || max < 1) {
    return null;
  }
  return max;
}

/** `details.requested_ticks` from a too-many-ticks refusal, or null. */
function requestedTicksOf(value: unknown): number | null {
  const requested = detailsOf(value)?.['requested_ticks'];
  if (typeof requested !== 'number' || !Number.isSafeInteger(requested) || requested < 0) {
    return null;
  }
  return requested;
}

/** The host's message, when the rejection carried one. */
function advanceMessageOf(value: unknown): string {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    const message = parsed?.['message'];
    return typeof message === 'string' ? message : value;
  }
  if (value instanceof Error) {
    return advanceMessageOf(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    const message = (value as Record<string, unknown>)['message'];
    return typeof message === 'string' ? message : '';
  }
  return '';
}

/** The correlation id, or '' when the rejection carried none. */
function advanceCorrelationOf(value: unknown): string {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    const correlation = parsed?.['correlation_id'];
    return typeof correlation === 'string' ? correlation : '';
  }
  if (value instanceof Error) {
    return advanceCorrelationOf(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    const correlation = (value as Record<string, unknown>)['correlation_id'];
    return typeof correlation === 'string' ? correlation : '';
  }
  return '';
}

/**
 * Explain a rejection.
 *
 * The client's own two errors come first: they never reached the host, so nothing has been
 * advanced and no code from the catalog describes what happened.
 */
export function explainAdvanceError(value: unknown): AdvanceFailure {
  const correlationId = advanceCorrelationOf(value);

  if (value instanceof AdvanceRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '推进参数无效（INVALID_ARGUMENT）',
      explanation:
        '这个请求在本地就被拒绝了，没有发到宿主，世界没有被推进。推进需要一个已选中的世界，' +
        '和一个 1 到上限之间的整数 tick 数。',
      recovery: '先在页面上选中一个世界，再点一个步进按钮。',
      retryable: false,
      correlationId,
      reason: null,
    };
  }

  if (value instanceof AdvanceDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '推进回执无法解析（INTERNAL）',
      explanation:
        '宿主返回的推进回执不满足它自己的字段约束：tick 倒退了、推进的 tick 数超过了上限、' +
        '或者 hash 与 id 的十六进制长度不对。这样的回执不能当作结果展示——' +
        '世界可能已经推进了，但这里显示的数字不可信。',
      recovery: '这是前端与宿主之间的契约问题，重试不会改变结果；请把这条错误连同 correlation id 一起报告。',
      retryable: false,
      correlationId,
      reason: null,
    };
  }

  const reason = readAdvanceReason(value);
  const message = advanceMessageOf(value);

  if (reason === REASON_ADVANCE_TOO_MANY_TICKS) {
    const limit = readAdvanceLimit(value);
    const requested = requestedTicksOf(value);
    const limitText = limit === null ? '上限' : `上限 ${limit}`;
    const askedText = requested === null ? '' : `这次请求了 ${requested} tick，`;
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: message,
      title: `一次推进的 tick 数超出上限（${REASON_ADVANCE_TOO_MANY_TICKS}）`,
      explanation:
        `${askedText}超过了单次${limitText}。这个上限不是世界的时间限制，而是为了让一次请求` +
        '在合理时间内返回；超出的请求在任何 tick 之前就被拒绝了，所以世界没有被推进，' +
        '也没有留下半截状态。',
      recovery: `改用不超过${limitText}的步数；需要更长的推进就分几次点击，每次都会从上次停下的 tick 继续。`,
      retryable: false,
      correlationId,
      reason,
    };
  }

  if (reason === REASON_ADVANCE_NOTHING_TO_DO) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: message,
      title: `没有要推进的 tick（${REASON_ADVANCE_NOTHING_TO_DO}）`,
      explanation:
        '请求要推进 0 个 tick。推进 0 个 tick 不会让世界发生任何变化，却会写一次快照，' +
        '所以宿主把它当成参数错误而不是成功。',
      recovery: '点一个大于 0 的步进按钮。',
      retryable: false,
      correlationId,
      reason,
    };
  }

  const fallback = explainProjectionError(value);
  return {
    ...fallback,
    // The host's own message is the only clue for the unreasoned failures — a tick that failed to
    // apply, or a save that could not keep ticks which are already in memory. Keep it.
    detail: message.trim() === '' ? fallback.detail : message,
    correlationId: correlationId.trim() === '' ? fallback.correlationId : correlationId,
    reason,
  };
}
