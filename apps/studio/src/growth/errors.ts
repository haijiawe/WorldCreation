/**
 * 把一次 `growth_export` 拒绝转成一行诚实的话。
 *
 * # 这里什么*不*算错误
 *
 * `narrative-store-missing` 永远到不了本文件。它是成功报告上的一个 `reason`，
 * 读作“这个世界还没讲过故事”，面板用自己的话说这件事。把它
 * 引到错误路径上，就会在导出完全做对时告诉用户导出失败，
 * 而那与把零条记录的导出说成空故事是同一种谎话。
 *
 * # 真正会到达这里的失败
 *
 * `crates/app-api/src/growth.rs` 恰有三种失败形态：
 *
 *   * growth 目录或某个文件无法写入——`ErrorCode::Internal`，附带
 *     `details.reason = growth-dir-unwritable`;
 *   * 叙事侧通道存在但无法打开或读取——`ErrorCode::Internal`，
 *     with **no** reason at all (the host only puts the path in the message);
 *   * 请求在任何工作开始前就被拒绝（错误的世界 id）——`ErrorCode::InvalidArgument`。
 *
 * 第三种与宿主的其他非法参数回答无法区分，因此它落到
 * 共享目录。第二种也没有可用于分键的 reason，因此同样落到
 * 共享目录——但面板仍会打印其中存在的任何 reason，并明说
 * 导出没有发生，于是“没有文件”永远不会被读成“空文件”。
 */
import { ErrorCode } from '@worldcreation/contracts';

import {
  explainProjectionError,
  type ProjectionFailure,
} from '../projection/errors';
import { GrowthDecodeError, GrowthRequestError } from './client';

/** 导出无法写自己的文件时附带的 `details.reason`。 */
export const REASON_GROWTH_DIR_UNWRITABLE = 'growth-dir-unwritable';

/** * 为本面板解释过的一次拒绝，原先有 reason 词时携带该原始词。 */
export interface GrowthFailure extends ProjectionFailure {
  /** * `details.reason` 完全按宿主拼写的样子，宿主没带时为 null。 */
  readonly reason: string | null;
}

/** * 解析 JSON 字符串且不抛出；不是对象时为 `null`。 */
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

/** * 当 `record.details.reason` 是非空字符串时取它。 */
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
 * `tauri::command` 拒绝可能以任何形状到达，这里取出其中的 reason 词：裸字符串、
 * JSON 编码的字符串、其 message 为上述之一的 `Error`，或一个已解码的对象。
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

/** 宿主返回的消息，当这次拒绝带了消息时。 */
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

/** * correlation id，或拒绝未携带时的 ''。 */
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
 * 解释一次拒绝。
 *
 * 客户端自己的两个错误排在最前：它们从未到达宿主，因此归咎于某个 store 或
 * 目录里的某个错误码，描述的会是一次根本没发出的请求。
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
    // 宿主的自己的消息常常是无原因失败（比如读不了的
    // narrative.sqlite）的唯一线索；保留它，而不是用目录里的通用文本替换它。
    detail: message.trim() === '' ? fallback.detail : message,
    correlationId: correlationId.trim() === '' ? fallback.correlationId : correlationId,
    reason,
  };
}
