/**
 * 把一次 `advance_world` 拒绝转成一句诚实的话。
 *
 * # 这里 *不* 算错误的东西
 *
 * 短推进不是失败。`advance_world` 在其截止时间停下，仍会以
 * 一份 `to_tick` 低于所请求目标的报告作答；那是关于这些 tick 花了多久的
 * 事实，面板会说“跑了 M 中的 N 个”，而不是把它路由进本文件。把它当作
 * 错误会招来一次重试，让世界再次推进，而这恰恰是刚等了 20 秒的
 * 用户最不想要的。
 *
 * # 确实会到达这里的失败
 *
 * `crates/app-api/src/advance.rs` 产生这些形状：
 *
 *   * `ticks == 0` — `ErrorCode::InvalidArgument`, `details.reason = advance_zero_ticks`;
 *   * `ticks > ADVANCE_MAX_TICKS` — `ErrorCode::InvalidArgument`,
 *     `details.reason = advance_too_many_ticks`，加上 `details.max_ticks` 与
 *     `details.requested_ticks`;
 *   * 未指明世界且没有打开的世界——`ErrorCode::InvalidArgument`，无理由，会落入
 *     共享目录；
 *   * 某个 tick 应用失败——`ErrorCode::Internal`，无理由；
 *   * tick 已运行但保存它们的存档失败——`ErrorCode::Internal`，无
 *     理由。这是面板绝不能软化的那一个：内存中的世界前进了，而磁盘
 *     没有。
 *   * 会话线程没有作答——来自工作区有界等待的 `ErrorCode::Internal`。
 *
 * 两条带理由的拒绝是面板能比目录解释得更好的仅有的两个，
 * 因为目录里没有“你一次请求了太多 tick”这一条。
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

/** 为面板解释过的拒绝，在有原始理由词时一并携带。 */
export interface AdvanceFailure extends ProjectionFailure {
  /** `details.reason`，与宿主的拼写完全一致；宿主未发送时为 null。 */
  readonly reason: string | null;
}

/** 解析 JSON 字符串而不抛出；不是对象时返回 `null`。 */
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

/** 拒绝所携带的 `details` 对象（当它有时）。 */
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

/** `record.details.reason`，当其是非空字符串时。 */
function reasonOfRecord(record: Record<string, unknown>): string | null {
  const details = detailsOf(record);
  const reason = details?.['reason'];
  if (typeof reason !== 'string' || reason.trim() === '') {
    return null;
  }
  return reason.trim();
}

/**
 * 从 `tauri::command` 拒绝可能到达的任何形状中取出理由词：裸字符串、
 * JSON 编码的字符串、消息为其中之一的 `Error`，或已解码的对象。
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
 * 来自“tick 过多”拒绝的 `details.max_ticks`，或 null。
 *
 * 从拒绝中读取而非硬编码，使下面的句子引述宿主
 * 实际执行的预算，即使 `ADVANCE_MAX_TICKS` 将来在一侧先于另一侧改变。
 */
export function readAdvanceLimit(value: unknown): number | null {
  const max = detailsOf(value)?.['max_ticks'];
  if (typeof max !== 'number' || !Number.isSafeInteger(max) || max < 1) {
    return null;
  }
  return max;
}

/** 来自“tick 过多”拒绝的 `details.requested_ticks`，或 null。 */
function requestedTicksOf(value: unknown): number | null {
  const requested = detailsOf(value)?.['requested_ticks'];
  if (typeof requested !== 'number' || !Number.isSafeInteger(requested) || requested < 0) {
    return null;
  }
  return requested;
}

/** 宿主自己的消息（当拒绝携带时）。 */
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

/** 关联 id；拒绝未携带时为 ''。 */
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
 * 解释一次拒绝。
 *
 * 客户端自己的两个错误排在最前：它们从未到达宿主，因此什么都没被
 * 推进，目录中也没有任何 code 能描述发生了什么。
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
    // 宿主自己的消息是那些无理由失败的唯一线索——一个应用失败的
    // tick，或一次无法保住已在内存中的 tick 的保存。保留它。
    detail: message.trim() === '' ? fallback.detail : message,
    correlationId: correlationId.trim() === '' ? fallback.correlationId : correlationId,
    reason,
  };
}
