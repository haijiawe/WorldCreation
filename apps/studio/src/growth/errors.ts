/**
 * Turning a `growth_export` rejection into one honest line.
 *
 * # What is *not* an error here
 *
 * `narrative-store-missing` never reaches this file. It is a `reason` on a successful report and
 * reads as "this world has not narrated yet", which the panel says in its own words. Routing it
 * into the error path would tell a user the export failed when it did exactly the right thing, and
 * that is the same lie as reporting a zero-record export as an empty story.
 *
 * # The failures that do reach it
 *
 * `crates/app-api/src/growth.rs` has exactly three failure shapes:
 *
 *   * the growth directory or a file cannot be written — `ErrorCode::Internal` with
 *     `details.reason = growth-dir-unwritable`;
 *   * the narrative side channel exists but cannot be opened or read — `ErrorCode::Internal`
 *     with **no** reason at all (the host only puts the path in the message);
 *   * the request was refused before any work (a bad world id) — `ErrorCode::InvalidArgument`.
 *
 * The third is indistinguishable from the host's other invalid-argument answers, so it falls
 * through to the shared catalog. The second has no reason to key on either, so it too falls
 * through — but the panel still prints whatever reason is there, and says plainly that the
 * export did not happen, so "no file" never reads as "empty file".
 */
import { ErrorCode } from '@worldcreation/contracts';

import {
  explainProjectionError,
  type ProjectionFailure,
} from '../projection/errors';
import { GrowthDecodeError, GrowthRequestError } from './client';

/** The `details.reason` the export attaches when it cannot write its own files. */
export const REASON_GROWTH_DIR_UNWRITABLE = 'growth-dir-unwritable';

/** A rejection explained for this panel, carrying the raw reason word when there was one. */
export interface GrowthFailure extends ProjectionFailure {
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

/** `record.details.reason` when it is a non-blank string. */
function reasonOfRecord(record: Record<string, unknown>): string | null {
  const details = record['details'];
  if (typeof details !== 'object' || details === null || Array.isArray(details)) {
    return null;
  }
  const reason = (details as Record<string, unknown>)['reason'];
  if (typeof reason !== 'string' || reason.trim() === '') {
    return null;
  }
  return reason.trim();
}

/**
 * The reason word from any shape a `tauri::command` rejection arrives in: a bare string, a
 * JSON-encoded string, an `Error` whose message is one of those, or an already-decoded object.
 */
export function readGrowthReason(value: unknown): string | null {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    return parsed === null ? null : reasonOfRecord(parsed);
  }
  if (value instanceof Error) {
    return readGrowthReason(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    return reasonOfRecord(value as Record<string, unknown>);
  }
  return null;
}

/** The host's message, when the rejection carried one. */
function growthMessageOf(value: unknown): string {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    const message = parsed?.['message'];
    return typeof message === 'string' ? message : value;
  }
  if (value instanceof Error) {
    return growthMessageOf(value.message);
  }
  if (typeof value === 'object' && value !== null && !Array.isArray(value)) {
    const message = (value as Record<string, unknown>)['message'];
    return typeof message === 'string' ? message : '';
  }
  return '';
}

/** The correlation id, or '' when the rejection carried none. */
function growthCorrelationOf(value: unknown): string {
  if (typeof value === 'string') {
    const parsed = fromJson(value);
    const correlation = parsed?.['correlation_id'];
    return typeof correlation === 'string' ? correlation : '';
  }
  if (value instanceof Error) {
    return growthCorrelationOf(value.message);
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
 * The client's own two errors come first: they never reached the host, so blaming a store or a
 * code from the catalog would describe a request that was never made.
 */
export function explainGrowthError(value: unknown): GrowthFailure {
  const correlationId = growthCorrelationOf(value);

  if (value instanceof GrowthRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '导出参数无效（INVALID_ARGUMENT）',
      explanation:
        '这个请求在本地就被拒绝了，没有发到宿主。成长档案的导出需要一个已经选中的世界，' +
        '而页面上的这个世界 id 是空的或者不合法。',
      recovery: '先在页面上选中一个世界，再点导出。',
      retryable: false,
      correlationId,
      reason: null,
    };
  }

  if (value instanceof GrowthDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '成长档案回执无法解析（INTERNAL）',
      explanation:
        '宿主返回的数据不满足它自己的字段约束：记录数、跳过数和叙事行数加起来对不上，' +
        '或者一份“没有叙事库”的回执却带着记录。这样的回执不能当作结果展示，' +
        '所以这里显示的是失败，而不是“导出了 0 条”。',
      recovery: '这是前端与宿主之间的契约问题，重试不会改变结果；请把这条错误连同 correlation id 一起报告。',
      retryable: false,
      correlationId,
      reason: null,
    };
  }

  const reason = readGrowthReason(value);
  const message = growthMessageOf(value);

  if (reason === REASON_GROWTH_DIR_UNWRITABLE) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: message,
      title: `成长档案写不出来（${REASON_GROWTH_DIR_UNWRITABLE}）`,
      explanation:
        '宿主读到了世界的叙事数据，但没能把 journal.jsonl / names.json 写进世界的 growth 目录。' +
        '导出是用临时文件加改名完成的，所以上一次成功的导出没有被写坏——但这一次没有任何新文件落地，' +
        '这里的失败不代表“导出了 0 条”。',
      recovery: '检查这个世界的 growth 目录是否可写（磁盘满、只读挂载、被杀毒软件锁住都可能），然后重新导出。',
      retryable: false,
      correlationId,
      reason,
    };
  }

  const fallback = explainProjectionError(value);
  return {
    ...fallback,
    // The host's own message is often the only clue for the un-reasoned failures (an unreadable
    // narrative.sqlite); keep it rather than replacing it with the catalog's generic text.
    detail: message.trim() === '' ? fallback.detail : message,
    correlationId: correlationId.trim() === '' ? fallback.correlationId : correlationId,
    reason,
  };
}
