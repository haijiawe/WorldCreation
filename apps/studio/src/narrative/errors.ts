/**
 * 叙事面板的文案与错误映射（JOB-0025，§9.6）。
 *
 * `projection/errors.ts` 已经为每个 `ErrorCode` 持有一条中文条目，而
 * 叙事命令复用了那十个错误码（contract §3.3：不新增错误码）。它有两处
 * 失败比共享措辞所表达的更具体，且这两处
 * 都携带在 `ApiError.details.reason` 里而不是错误码里——app-api
 * 无法在不改动冻结的线上词表的前提下新增一个 `ErrorCode` 变体：
 * vocabulary:
 *
 *   * `reason = "world-not-found"`——所指名的世界（或屏幕上的世界）
 *     不存在。共享的 `INVALID_ARGUMENT` 文案讲的是 view /
 *     cursor / page size，在这里会误导。
 *   * `reason = "NARRATIVE_STORE_UNAVAILABLE"`——侧通道未打开或
 *     无法读取。这*不是*“这个世界没有文字”：面板必须
 *     绝不把它渲染成空列表，否则一个坏掉的 store 会看起来像
 *     一个从未开过口的世界。
 *
 * `toTypedApiError` 刻意丢弃 `details`（五状态 UI 只需要
 * code / message / correlation id），因此本模块从原始
 * 拒绝对象里读出 reason，再把其余部分委派给投影错误码目录。
 */
import { ErrorCode } from '@worldcreation/contracts';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { NarrativeDecodeError, NarrativeRequestError } from './client';

/** `app-api` 为已关闭的 store 放入 `details.reason` 的逐字理由。 */
export const REASON_STORE_UNAVAILABLE = 'NARRATIVE_STORE_UNAVAILABLE';

/** * `app-api` 为未知世界放进 `details.reason` 的那个 reason。 */
export const REASON_WORLD_NOT_FOUND = 'world-not-found';

/**
 * 从传输层拒绝时所带的任何对象里读出 `details.reason`。
 *
 * Tauri 拒绝时抛出序列化后的 `ApiError` 对象；有些传输把
 * 同一份 payload 以 JSON 字符串传过来，或作为一个 `Error`，其 message 就是那段
 * JSON。三种都在这里读取，任何读不出来的都一律视为 `null`，于是
 * 通用目录仍然适用。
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
    // 不是 JSON；调用方回退到通用目录。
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
 * 把 `NarrativeClient` 的任何拒绝映射为面板渲染的文案。
 *
 * 顺序很重要：先客户端自身的拒绝（它们从未到达后端，
 * 也没有 correlation id），然后是两个与 reason 有关的情形，再是
 * 其余一切交给共享的投影目录（`BACKPRESSURE` 仍然是
 * backpressure，`STALE_REVISION` 仍然是刷新提示，依此类推）。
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

/** 拒绝的类型化消息，用于细节行。 */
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

/** * 一次拒绝的 correlation id，载荷不带时为 `''`。 */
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