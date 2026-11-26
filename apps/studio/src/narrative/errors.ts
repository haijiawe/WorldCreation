/**
 * Copy and error mapping for the narrative panel (JOB-0025, §9.6).
 *
 * `projection/errors.ts` already owns one Chinese entry per `ErrorCode`, and the
 * narrative command reuses those ten codes (contract §3.3: no new codes). Two
 * of its failures are more specific than the shared wording can say, and both
 * are carried in `ApiError.details.reason` rather than in the code — the app-api
 * could not add an `ErrorCode` variant without changing the frozen wire
 * vocabulary:
 *
 *   * `reason = "world-not-found"` — the world named (or the world on screen)
 *     does not exist. The shared `INVALID_ARGUMENT` copy talks about view /
 *     cursor / page size, which would mislead here.
 *   * `reason = "NARRATIVE_STORE_UNAVAILABLE"` — the side channel is not open or
 *     cannot be read. This is *not* "this world has no prose": the panel must
 *     never render it as an empty list, or a broken store would look like a
 *     world that never spoke.
 *
 * `toTypedApiError` deliberately drops `details` (the five-state UI only needs
 * code / message / correlation id), so this module reads the reason from the raw
 * rejection before delegating the rest to the projection catalog.
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { NarrativeDecodeError, NarrativeRequestError } from './client';

/** The verbatim reason `app-api` puts in `details.reason` for a closed store. */
export const REASON_STORE_UNAVAILABLE = 'NARRATIVE_STORE_UNAVAILABLE';

/** The reason `app-api` puts in `details.reason` for an unknown world. */
export const REASON_WORLD_NOT_FOUND = 'world-not-found';

/**
 * Reads `details.reason` out of whatever the transport rejected with.
 *
 * Tauri rejects with the serialised `ApiError` object; some transports hand the
 * same payload over as a JSON string or as an `Error` whose message is that
 * JSON. All three are read here, and anything unreadable is simply `null` so the
 * generic catalog still applies.
 */
export function readReason(value: unknown): string | null {
  if (typeof value === 'string') {
    return reasonOfRecord(fromJson(value));
  }
  if (value instanceof Error) {
    return reasonOfRecord(fromJson(value.message));
  }
  if (typeof value === 'object' && value !== null) {
    return reasonOfRecord(value as Record<string, unknown>);
  }
  return null;
}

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
  } catch {
    // Not JSON; the caller falls back to the generic catalog.
  }
  return null;
}

function reasonOfRecord(record: Record<string, unknown> | null): string | null {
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

/**
 * Maps any rejection from `NarrativeClient` to the copy the panel renders.
 *
 * Order matters: the client's own refusals first (they never reach the backend
 * and have no correlation id), then the two reason-specific cases, then the
 * shared projection catalog for everything else (`BACKPRESSURE` stays
 * backpressure, `STALE_REVISION` stays a refresh prompt, and so on).
 */
export function explainNarrativeError(value: unknown): ProjectionFailure {
  if (value instanceof NarrativeRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '叙事查询参数无效（INVALID_ARGUMENT）',
      explanation:
        '这个请求在离开页面之前就被拒绝了：世界 id 不能是空字符串（要读当前选中世界就干脆不要传），tick 与 limit 必须是非负的安全整数。原样重试同一个请求不会成功。',
      recovery: '清空世界 id 以读取当前世界，或从世界列表里重新选择一个世界后再加载。',
      retryable: false,
      correlationId: '',
    };
  }

  if (value instanceof NarrativeDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '叙事数据无法解析',
      explanation:
        '后端返回的叙事批次与冻结的 §3.2 形状不一致（字段缺失、类型错误、tick/sequence 超出安全整数，或 text_hash 不是 64 位小写十六进制）。页面不会猜测字段含义，也不会用空列表掩盖它。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端 DTO 对齐。',
      retryable: false,
      correlationId: '',
    };
  }

  const reason = readReason(value);
  if (reason === REASON_WORLD_NOT_FOUND) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: messageOf(value),
      title: '这个世界不存在（WORLD_NOT_FOUND）',
      explanation:
        '请求指向的世界没有存档索引：可能是世界已被删除、id 写错了，或者宿主还没有打开任何世界（省略 world_id 时读的是“屏幕上那个世界”）。',
      recovery:
        '先在左上角的世界列表里选择一个存在的世界，或者带上正确的 world_id 重试。',
      retryable: false,
      correlationId: correlationOf(value),
    };
  }

  if (reason === REASON_STORE_UNAVAILABLE) {
    return {
      kind: 'retryable',
      code: ErrorCode.Internal,
      detail: messageOf(value),
      title: '模型嗓音（旁路存储）不可用',
      explanation:
        '旁路叙事库 narrative.sqlite 打不开或读不了。这不等于“这个世界没有散文”：世界状态、投影与模拟都不受影响，缺的只是模型对已接受提案的描述这一层。',
      recovery:
        '稍后重试；如果持续失败，检查该世界目录下的 narrative.sqlite 是否被其他进程占用或已损坏。世界本身不需要修复。',
      retryable: true,
      correlationId: correlationOf(value),
    };
  }

  return explainProjectionError(value);
}

/** The typed message of a rejection, for the detail line. */
function messageOf(value: unknown): string {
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
function correlationOf(value: unknown): string {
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