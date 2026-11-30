/**
 * AI sidecar 状态值对象，严格解码（JOB-0005 §4.6/§4.7）。
 *
 * PROVENANCE —— 编辑下面的类型之前先读这段。
 *
 * `AiStatus` 是*生成的*线格式 DTO（`app_api::AiStatusDto`，§4.7.1），由 `just generate`
 * 经 `packages/contracts` 导出，只加一个收窄：线格式
 * 把 `mode` 当作普通 `string` 携带——这是有意的，好让长出第六种
 * 模式的 sidecar 仍能作为状态解码——而本应用只在 `parseAiStatus`
 * 对照 `AI_MODES` 检查过它之后，才把它收窄为闭集 `AiMode`
 * 联合。其他每个字段都是生成类型逐字照搬，所以 `just check-generated` 是
 * 形状的权威，本文件不会再次与 Rust DTO 漂移。
 *
 * 解码规则（每一条都由 `status.test.ts` 钉住）：
 *
 * - `enabled` 是布尔；`mode` 是五个冻结字符串之一。未知
 *   模式被拒绝，而不是作为裸字符串显示：徽标与降级
 *   横幅都以它为键，所以无法识别的模式会悄悄渲染
 *   错误的健康状态。
 * - `queued` / `in_flight` 是 u32：数字、整数、0..=4294967295。
 *   负数或小数值是契约不匹配。
 * - 三个 proposal 计数器加上 `requests_dropped` 是 u64，必须
 *   以十进制字符串到达（§5.3.1 第 1 项）。JSON 数字被拒绝而不是
 *   被强制转换，正如 `projection/client.ts`：超过 2^53，精度
 *   已经丢失，再把它字符串化就是给损坏的状态洗白。
 * - `last_error`、`model_id`、`last_latency_ms` 是普通 `Option`，所以它们
 *   总是存在，为空时为 `null`。缺失的键是契约不匹配，
 *   而不是可以猜的东西。`last_latency_ms` 是唯一以
 *   JSON 数字跨界的 `u64`（§4.7.1）：它是远低于 2^53 的毫秒读数，
 *   而 UI 会格式化它，所以那里拒绝十进制字符串。
 * - 未知的多余键被容忍：sidecar 可能长出字段，拒绝
 *   它们会让面板在一次纯粹追加式的后端变更上崩溃。
 */
import type { AiStatusDto } from '@worldcreation/contracts';

import { AI_MODE_LABELS, AI_MODES, type AiMode } from './modes';

/**
 * 解码后的 AI 状态：生成的 §4.7.1 DTO，`mode` 已收窄。
 *
 * 用 `Omit` 而不是手写接口，因为这十一个字段冻结在
 * `crates/app-api/src/ai.rs`；其中任何一个在那里改名，本类型就随之改变，
 * 面板会编译失败，而不是在运行时读 `undefined`。
 */
export type AiStatus = Omit<AiStatusDto, 'mode'> & {
  /** 始终是 `AI_MODES` 之一；其他值都已被 `parseAiStatus` 拒绝。 */
  readonly mode: AiMode;
};

/**
 * 某个 AI 状态 payload 不匹配冻结 DTO。
 *
 * 与传输层 `ApiError` 不同：重试同一调用无法修复
 * schema 不匹配，所以 `ai/errors.ts` 把它映射为带自身说明的
 * 不可重试失败。
 */
export class AiDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AiDecodeError';
  }
}

/** u32 线上字段可承载的最大值。 */
const U32_MAX = 4_294_967_295;

/**
 * 解码一个 `ai_status` / `set_ai_enabled` payload。
 *
 * 两个命令返回同一 DTO（§4.6），所以两者都经过本函数——
 * 开关不能最终信任比初次读取更宽松的解码器。
 */
export function parseAiStatus(value: unknown): AiStatus {
  const record = requireRecord(value, 'ai_status');

  const mode = readString(record, 'mode', 'ai_status');
  if (!isAiMode(mode)) {
    throw new AiDecodeError(
      `ai_status.mode must be one of ${AI_MODES.join(' | ')}, got ${describe(mode)} (${String(mode)})`,
    );
  }

  return {
    enabled: readBoolean(record, 'enabled', 'ai_status'),
    mode,
    queued: readU32(record, 'queued', 'ai_status'),
    in_flight: readU32(record, 'in_flight', 'ai_status'),
    proposals_accepted: readU64Text(record, 'proposals_accepted', 'ai_status'),
    proposals_rejected: readU64Text(record, 'proposals_rejected', 'ai_status'),
    proposals_expired: readU64Text(record, 'proposals_expired', 'ai_status'),
    requests_dropped: readU64Text(record, 'requests_dropped', 'ai_status'),
    last_error: readNullableString(record, 'last_error', 'ai_status'),
    model_id: readNullableString(record, 'model_id', 'ai_status'),
    last_latency_ms: readNullableU32(record, 'last_latency_ms', 'ai_status'),
  };
}

/** 针对五个冻结模式字符串的运行时守卫。 */
export function isAiMode(value: unknown): value is AiMode {
  return typeof value === 'string' && (AI_MODES as readonly string[]).includes(value);
}

/**
 * AI 侧当前是否无法提供 proposal。
 *
 * `disabled` 不是“不可用”——那是用户把 AI 关掉——而
 * `ready` 自然是可用的。其余三个意味着模型缺失、
 * 降级（回退）或反复失败；面板显示显式
 * "AI 不可用，世界仍在推进" banner for them, on top of the ready state, without
 * 而不是把它们变成第六种状态（契约 §4.7）。
 */
export function isModelUnavailable(mode: AiMode): boolean {
  return mode === 'no_model' || mode === 'degraded' || mode === 'failing';
}

/** 模式徽标的人读标签；穷尽覆盖，新增模式会变成类型检查错误。 */
export function modeLabel(mode: AiMode): string {
  return AI_MODE_LABELS[mode];
}

function readU64Text(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new AiDecodeError(`${path}.${key} must be a u64 decimal string, got ${describe(raw)}`);
  }
  return raw;
}

function readU32(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0 || raw > U32_MAX) {
    throw new AiDecodeError(
      `${path}.${key} must be a u32 integer in 0..=${U32_MAX}, got ${describe(raw)} (${String(raw)})`,
    );
  }
  return raw;
}

function readNullableU32(record: Record<string, unknown>, key: string, path: string): number | null {
  if (!(key in record)) {
    throw new AiDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 item 5)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0 || raw > U32_MAX) {
    throw new AiDecodeError(
      `${path}.${key} must be null or a u32 integer in 0..=${U32_MAX}, got ${describe(raw)} (${String(raw)})`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new AiDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new AiDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 item 5)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string') {
    throw new AiDecodeError(`${path}.${key} must be a string or null, got ${describe(raw)}`);
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new AiDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
  }
  return raw;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, unknown>;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  const record = asRecord(value);
  if (record === null) {
    throw new AiDecodeError(`${what} must be an object, got ${describe(value)}`);
  }
  return record;
}

/** 把意外值渲染成简短安全的形式，用于解码错误消息。 */
function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (Array.isArray(value)) {
    return 'array';
  }
  return typeof value;
}