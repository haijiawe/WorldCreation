/**
 * 叙事读取路径的传输层（`narrative_query`，JOB-0025）。
 *
 * 侧信道 `narrative.sqlite` 持有
 * `docs/05-domain-runtime-contracts.md` §9.6 的*表演层*：模型就
 * 一条被接受的 proposal 写下的句子。它们不是世界状态，从不进入 `WorldState`，
 * `state_hash` 也不覆盖它们。这正是本模块的批类型
 * 刻意与 `ProjectionPage` 分开的原因：混在一起会诱使
 * 调用方把散文当作事实。
 *
 * wire 形状（契约 §3.2，已冻结）：
 *
 *   { world_id, tick: number | null,
 *     rows: [{ tick, sequence, proposal_id, text, text_hash, intact }],
 *     total, truncated }
 *
 * 数字如何检查：Rust 侧在这里把 `u64` 序列化为 JSON
 * *number*（与投影 DTO 不同，后者用十进制字符串），因此
 * 解码器只接受处于 `Number.isSafeInteger` 范围内的整数。一个 tick 或
 * sequence 超过 2^53-1 的世界会被报告为解码失败，而不是
 * 被悄悄四舍五入——被舍入的 tick 会指向错误的行。
 */
import { invoke } from '@tauri-apps/api/core';

/** 本模块背后唯一的命令（宿主 `narrative_query`，§3.1）。 */
export const NARRATIVE_QUERY_COMMAND = 'narrative_query';

/** `limit` 缺省时宿主采用的默认页大小（§3.1）。 */
export const DEFAULT_NARRATIVE_LIMIT = 200;

/** 宿主会把任何 `limit` 钳到的硬上限（§3.1）。 */
export const MAX_NARRATIVE_LIMIT = 1_000;

/** 一条已存储的句子，字段名与 §3.2 完全一致。 */
export interface NarrativeRow {
  readonly tick: number;
  readonly sequence: number;
  readonly proposal_id: string;
  readonly text: string;
  /** `text` 的 blake3，64 位小写十六进制。 */
  readonly text_hash: string;
  /**
   * store 自身的判定：`text` 是否仍与 `text_hash` 相符？`false`
   * 意味着该行在写者之外被改动（或已损坏），而不是
   * 世界不一致——散文不属于世界。
   */
  readonly intact: boolean;
}

/** §3.2 的批次：某个 tick 的行，或 `tick` 为 null 时的整个世界。 */
export interface NarrativeBatch {
  readonly world_id: string;
  /** 实际读到的 tick；读整个世界时为 `null`。 */
  readonly tick: number | null;
  readonly rows: readonly NarrativeRow[];
  /** 范围内的真实行数，与 `rows.length` 无关。 */
  readonly total: number;
  /** `total > rows.length`：调用方看到的是前缀。 */
  readonly truncated: boolean;
}

/**
 * 调用方可以请求什么（§3.1）。每个字段都可选，而省略
 * 是有意义的：没有 `worldId` 表示请求宿主当前打开的世界，
 * 没有 `tick` 表示整个世界，没有 `limit` 表示宿主默认值。
 */
export interface NarrativeQueryOptions {
  readonly worldId?: string | null;
  readonly tick?: number | null;
  readonly limit?: number | null;
}

export interface NarrativeClient {
  queryNarrative(options?: NarrativeQueryOptions): Promise<NarrativeBatch>;
}

/**
 * 不匹配 §3.2 的 payload。
 *
 * 抛出而不是强制转换字段：缺失 `intact` 标志的批绝不能
 * 被渲染成“一切正常”，缺失 `total` 也绝不能
 * 变成 `rows.length`。
 */
export class NarrativeDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'NarrativeDecodeError';
  }
}

/**
 * 客户端在离开页面之前就拒绝的请求（空世界 id、
 * 负数或非整数的 tick/limit）。对应 `ProjectionRequestError`。
 */
export class NarrativeRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'NarrativeRequestError';
  }
}

/** invoke 参数：冻结的 §3.1 snake_case 参数名。 */
/**
 * 命令参数，恰好是 §3.1 声明的三个字段。
 *
 * 索引签名不是偷懒：`invoke` 接受 `Record<string, unknown>`，
 * 没有它的具名 interface 不可赋值。保留这三个已知
 * 键的类型，意味着拼错（`worldId`、`tickk`）仍是编译错误，而
 * 索引签名只满足传输层的形状。
 */
interface NarrativeWireRequest {
  readonly [key: string]: unknown;
  world_id?: string;
  tick?: number;
  limit?: number;
}

/**
 * 构造命令参数。
 *
 * 没有 `world_id` 时完全省略它：宿主把它声明为
 * `Option<String>`，而缺失键正是 Tauri 发送 `None` 的方式（“屏幕上
 * 的世界”情形）。改发 `world_id: ""` 会是另一个不同的请求。
 */
function buildWireRequest(options: NarrativeQueryOptions): NarrativeWireRequest {
  const worldId = options.worldId ?? null;
  if (worldId !== null && worldId.trim() === '') {
    throw new NarrativeRequestError(
      'worldId is empty: omit it to read the world on screen, or pass the id to read a specific one (contract §3.1)',
    );
  }

  const tick = options.tick ?? null;
  if (tick !== null && (!Number.isSafeInteger(tick) || tick < 0)) {
    throw new NarrativeRequestError(
      `tick ${String(tick)} is not a u64 this page can represent: it must be a non-negative safe integer (contract §3.1)`,
    );
  }

  const limit = options.limit ?? null;
  if (limit !== null && (!Number.isSafeInteger(limit) || limit < 0)) {
    throw new NarrativeRequestError(
      `limit ${String(limit)} is not a u32 this page can represent: it must be a non-negative safe integer (contract §3.1)`,
    );
  }

  // 缺失，绝非 `null`：宿主反序列化三个 `Option<_>` 字段，而
  // “缺失”正是 §3.1 表达“当前世界” / “整个世界”的方式。发送
  // 显式 null 也会反序列化为 None，但一份从不携带
  // 该键的 payload 不会被任何其他消费者误读成“显式为空”。
  return {
    ...(worldId === null ? {} : { world_id: worldId.trim() }),
    ...(tick === null ? {} : { tick }),
    ...(limit === null ? {} : { limit }),
  };
}

/** 生产客户端：一次 `invoke`，然后严格解码。 */
export function createTauriNarrativeClient(): NarrativeClient {
  return {
    async queryNarrative(options = {}) {
      const request = buildWireRequest(options);
      const raw = await invoke<unknown>(NARRATIVE_QUERY_COMMAND, request);
      const batch = parseNarrativeBatch(raw);
      if (request.world_id !== undefined && batch.world_id !== request.world_id) {
        throw new NarrativeDecodeError(
          `narrative.world_id is ${batch.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (request.tick !== undefined && request.tick !== null && batch.tick !== request.tick) {
        throw new NarrativeDecodeError(
          `narrative.tick is ${String(batch.tick)} but the request asked for ${request.tick}`,
        );
      }
      return batch;
    },
  };
}

/** 给 mock 客户端用的确定性数据；永不持久化，也不是世界状态。 */
export interface MockNarrativeData {
  readonly worldId?: string;
  readonly tick?: number | null;
  readonly rows?: readonly NarrativeRow[];
  /** 覆盖推导出的合计；用来测试被截断的视图。 */
  readonly total?: number;
  /** 在请求的 limit 之上再套一层服务端页大小。 */
  readonly pageSize?: number;
}

/**
 * 仅测试/开发用的内存行客户端。
 *
 * 它的存在是为了让组件测试无需桌面运行时
 * 就能渲染三种状态。它拒绝真实客户端所拒绝的同样请求，因此测试
 * 无法掩盖缺失的世界 id。
 */
export function createMockNarrativeClient(data: MockNarrativeData = {}): NarrativeClient {
  const worldId = data.worldId ?? 'world-1';
  const tick = data.tick ?? null;
  const rows = data.rows ?? [];
  const pageSize = data.pageSize ?? DEFAULT_NARRATIVE_LIMIT;

  return {
    async queryNarrative(options = {}) {
      const request = buildWireRequest(options);
      // 限定到某个 tick 的数据集，在调用方不指定时
      // 就应答那个 tick；`null` 表示 mock store 覆盖整个世界。
      const scope = request.tick ?? tick;
      const inScope =
        scope === null ? rows : rows.filter((row) => row.tick === scope);
      const total = data.total ?? inScope.length;
      const cap = Math.min(
        Math.max(1, request.limit ?? pageSize),
        pageSize,
      );
      const served = inScope.slice(0, cap);
      return {
        world_id: request.world_id ?? worldId,
        tick: scope,
        rows: [...served],
        total,
        truncated: total > served.length,
      };
    },
  };
}

/** 解码 §3.2 的批次，凡不是该形状的一律拒绝。 */
export function parseNarrativeBatch(value: unknown): NarrativeBatch {
  const record = requireRecord(value, 'narrative batch');
  const rowsValue = record['rows'];
  if (!Array.isArray(rowsValue)) {
    throw new NarrativeDecodeError('narrative.rows must be an array (contract §3.2)');
  }

  const rows = rowsValue.map((row, index) => parseNarrativeRow(row, `rows[${index}]`));
  const total = readU64(record, 'total', 'narrative');
  if (total < rows.length) {
    throw new NarrativeDecodeError(
      `narrative.total is ${total} but ${rows.length} rows were returned: total is the real row count, never smaller than the page (contract §3.2)`,
    );
  }

  return {
    world_id: readString(record, 'world_id', 'narrative'),
    tick: readNullableU64(record, 'tick', 'narrative'),
    rows,
    total,
    truncated: readBoolean(record, 'truncated', 'narrative'),
  };
}

function parseNarrativeRow(value: unknown, path: string): NarrativeRow {
  const record = requireRecord(value, `narrative.${path}`);
  const text = readString(record, 'text', `narrative.${path}`);
  if (text === '') {
    throw new NarrativeDecodeError(
      `narrative.${path}.text is empty: the store rejects empty prose, so an empty string here means a foreign writer`,
    );
  }
  const textHash = readString(record, 'text_hash', `narrative.${path}`);
  if (!/^[0-9a-f]{64}$/.test(textHash)) {
    throw new NarrativeDecodeError(
      `narrative.${path}.text_hash must be 64 lowercase hex digits (a blake3 digest), got ${describe(textHash)}`,
    );
  }

  return {
    tick: readU64(record, 'tick', `narrative.${path}`),
    sequence: readU64(record, 'sequence', `narrative.${path}`),
    proposal_id: readString(record, 'proposal_id', `narrative.${path}`),
    text,
    text_hash: textHash,
    intact: readBoolean(record, 'intact', `narrative.${path}`),
  };
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new NarrativeDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a string, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(
  record: Record<string, unknown>,
  key: string,
  path: string,
): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a boolean, got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * 从 JSON number 读取无符号 64 位计数。
 *
 * §3.2 把它们序列化为 number，因此解码器只接受安全整数：
 * 超过 `Number.MAX_SAFE_INTEGER` 的值无法精确比较或显示，
 * 而猜测会比说出来更糟。
 */
function readU64(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number, contract §3.2), got ${describe(value)}`,
    );
  }
  return value;
}

function readNullableU64(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number | null {
  if (record[key] === null) {
    return null;
  }
  return readU64(record, key, path);
}

function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (value === undefined) {
    return 'undefined';
  }
  if (typeof value === 'string') {
    return JSON.stringify(value);
  }
  if (typeof value === 'number' || typeof value === 'boolean') {
    return String(value);
  }
  if (Array.isArray(value)) {
    return 'an array';
  }
  return typeof value;
}