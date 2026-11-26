/**
 * 宿主命令 `entity_history` 的前端传输层（JOB-0109 器物履历）。
 *
 * ## 为什么单独一层
 *
 * 与 `state/client.ts` 同样的分工：`invoke` 只出现在这个文件里，面板拿到的是已经解码、
 * 已经校验过形状的 `EntityHistoryDto`。这样面板的测试可以塞一个桩客户端，不必碰 Tauri。
 *
 * ## 三个会咬人的线格式细节
 *
 * 1. 命令声明了 `rename_all = "snake_case"`，所以 webview 必须发 `world_id` /
 *    `entity_id` / `limit`；写成 `worldId` 在宿主那边就是一个「缺参数」。
 * 2. `tick` 与 `now_tick` 是 Rust 的 `u64`，线上是十进制字符串，这里原样保留成
 *    字符串，从不 `Number()`——超过 2^53 的 tick 转过去就悄悄变了值。
 * 3. `sequence` 是 `Option<u32>`：状态推导出来的行（比如建筑落成）没有事件序号，
 *    线上是 `null`。`null` 与「字段缺失」必须分开看：缺失说明宿主不是这一版。
 */
import { invoke } from '@tauri-apps/api/core';

import { ErrorCode } from '@worldcreation/contracts';
import type { EntityHistoryDto } from '@worldcreation/contracts';

/** 命令名，导出成常量，测试对着它断言。 */
export const ENTITY_HISTORY_COMMAND = 'entity_history';

/** 省略 `limit` 时宿主用的默认值，与 Rust 侧 `DEFAULT_HISTORY_LIMIT` 一致。 */
export const DEFAULT_HISTORY_LIMIT = 100;

/** 宿主接受的最大 `limit`，与 Rust 侧 `MAX_HISTORY_LIMIT` 一致。 */
export const MAX_HISTORY_LIMIT = 1000;

/** 一次履历请求的 snake_case 形状。 */
export interface EntityHistoryRequest {
  readonly world_id: string;
  readonly entity_id: string;
  readonly limit?: number;
}

/** 读履历时给的选项。 */
export interface EntityHistoryOptions {
  /** 不传就用客户端上绑的世界。 */
  readonly worldId?: string;
  /** 不传由宿主补默认值 100。 */
  readonly limit?: number;
}

/** 可注入的传输层：面板只认这一个方法。 */
export interface EntityHistoryClient {
  /** 读一个实体的履历，tick 倒序（新的在前）。 */
  history(entityId: string, options?: EntityHistoryOptions): Promise<EntityHistoryDto>;
}

/** 宿主拒绝了这次读取；带稳定的错误码与 `details.reason`。 */
export class HistoryReadError extends Error {
  readonly code: string | null;
  readonly reason: string | null;

  constructor(message: string, options: { readonly code?: string; readonly reason?: string } = {}) {
    super(message);
    this.name = 'HistoryReadError';
    this.code = options.code ?? null;
    this.reason = options.reason ?? null;
  }
}

/** 宿主答了，但形状不是这个前端编译时认识的那一版。 */
export class HistoryDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'HistoryDecodeError';
  }
}

/** 空 world_id 的宿主原文；本地拒绝时复用它，两条路径给出同一段 reason。 */
const MISSING_WORLD_ID_REASON = 'missing world_id; the request must name the world to project';

/** 空 entity_id 的宿主原文，同上。 */
const MISSING_ENTITY_ID_REASON = 'missing entity_id; the request must name the entity to look up';

/** limit 越界的原因码，与 Rust 侧 `REASON_LIMIT_OUT_OF_RANGE` 逐字一致。 */
const LIMIT_OUT_OF_RANGE_REASON = 'limit-out-of-range';

/**
 * 把一份履历请求拼成 snake_case，空值在本地就拒掉。
 *
 * 这里**不**替调用方挑世界，也**不**把越界的 `limit` 夹到边界上：宿主对这两种情况各有一个
 * 原因码，本地悄悄修好会让界面永远看不到「你要的那一段其实被截了」。
 */
export function buildEntityHistoryRequest(
  entityId: string,
  options: EntityHistoryOptions | undefined,
): EntityHistoryRequest {
  const worldId = typeof options?.worldId === 'string' ? options.worldId.trim() : '';
  if (worldId.length === 0) {
    throw new HistoryReadError('读取实体履历需要 world_id：没有绑定世界时不要调用该命令。', {
      code: ErrorCode.InvalidArgument,
      reason: MISSING_WORLD_ID_REASON,
    });
  }
  const id = typeof entityId === 'string' ? entityId.trim() : '';
  if (id.length === 0) {
    throw new HistoryReadError('读取实体履历需要 entity_id：没有选中实体时不要调用该命令。', {
      code: ErrorCode.InvalidArgument,
      reason: MISSING_ENTITY_ID_REASON,
    });
  }
  const request: { world_id: string; entity_id: string; limit?: number } = {
    world_id: worldId,
    entity_id: id,
  };
  if (options?.limit !== undefined) {
    const limit = options.limit;
    if (!Number.isSafeInteger(limit) || limit <= 0 || limit > MAX_HISTORY_LIMIT) {
      throw new HistoryReadError(
        '履历的 limit 必须是 1..=' + MAX_HISTORY_LIMIT + ' 之间的整数，收到 ' + describe(limit) + '。',
        { code: ErrorCode.InvalidArgument, reason: LIMIT_OUT_OF_RANGE_REASON },
      );
    }
    request.limit = limit;
  }
  return request;
}

/**
 * 真客户端：`invoke` 只在这个文件里出现一次。
 *
 * `worldId` 可以绑在客户端上（界面通常只关心一个世界），也可以每次调用现给。
 */
export function createTauriEntityHistoryClient(worldId?: string): EntityHistoryClient {
  return {
    async history(entityId, options) {
      const request = buildEntityHistoryRequest(entityId, {
        worldId: options?.worldId ?? worldId,
        limit: options?.limit,
      });
      /*
       * 参数写成对象字面量而不是直接传 request：invoke 要求 Record<string, unknown>，
       * 而 interface 没有隐式索引签名。limit 省略时连键都不发，让宿主自己补默认值。
       */
      const raw = await invoke<unknown>(ENTITY_HISTORY_COMMAND, {
        world_id: request.world_id,
        entity_id: request.entity_id,
        ...(request.limit === undefined ? {} : { limit: request.limit }),
      });
      return decodeEntityHistoryAnswer(raw, request);
    },
  };
}

/** 桩客户端的数据。 */
export interface StubEntityHistoryData {
  /** 按实体 id 给的答案；没给这个 id 就回一份空履历（形状与宿主一致）。 */
  readonly answers?: Readonly<Record<string, unknown>>;
  /** 注入的读取失败（原样抛出），给「读不出来」的测试用。 */
  readonly error?: unknown;
  /** 记录每一次实际发出的请求。 */
  readonly onRead?: (entityId: string, worldId: string, limit: number | undefined) => void;
}

/**
 * 测试用桩客户端。
 *
 * 默认答案是一份合法但空的历史：`returned` 与 `rows` 都是 0，`notes` 为空。空历史与读取
 * 失败在界面上是两种文案，所以桩必须能分别造出来——失败走 `error`，空历史走默认值。
 */
export function createStubEntityHistoryClient(data: StubEntityHistoryData = {}): EntityHistoryClient {
  return {
    async history(entityId, options) {
      const request = buildEntityHistoryRequest(entityId, {
        worldId: options?.worldId,
        limit: options?.limit,
      });
      data.onRead?.(request.entity_id, request.world_id, request.limit);
      if (data.error !== undefined) {
        throw data.error;
      }
      const answer = data.answers?.[request.entity_id] ?? emptyAnswer(request);
      return decodeEntityHistoryAnswer(answer, request);
    },
  };
}

/** 一份合法的空履历，字段与宿主的一致（含中文说明那一段）。 */
function emptyAnswer(request: EntityHistoryRequest): unknown {
  return {
    world_id: request.world_id,
    entity_id: request.entity_id,
    entity_kind: 'unknown',
    entity_kind_name: '未知',
    order: 'newest_first',
    now_tick: '0',
    limit: request.limit ?? DEFAULT_HISTORY_LIMIT,
    returned: 0,
    truncated: false,
    coverage: 'complete',
    notes: [],
    rows: [],
  };
}

/**
 * 解码并校验一份履历答案。
 *
 * 校验顺序是有意的：先确认它答的是**我问的那个实体**，再看行。否则一个错位的答案会以
 * 别人的历史出现在界面上，而界面无法分辨。
 */
export function decodeEntityHistoryAnswer(
  value: unknown,
  expected: { readonly world_id: string; readonly entity_id: string },
): EntityHistoryDto {
  const record = requireRecord(value, ENTITY_HISTORY_COMMAND);

  const worldId = readString(record, 'world_id', ENTITY_HISTORY_COMMAND);
  if (worldId !== expected.world_id) {
    throw new HistoryDecodeError(
      '宿主返回的 world_id 是 ' + describe(worldId) + '，请求的是 ' + describe(expected.world_id) + '。',
    );
  }
  const entityId = readString(record, 'entity_id', ENTITY_HISTORY_COMMAND);
  if (entityId !== expected.entity_id) {
    throw new HistoryDecodeError(
      '宿主返回的 entity_id 是 ' + describe(entityId) + '，请求的是 ' + describe(expected.entity_id) + '。',
    );
  }

  readString(record, 'entity_kind', ENTITY_HISTORY_COMMAND);
  readString(record, 'entity_kind_name', ENTITY_HISTORY_COMMAND);
  readString(record, 'order', ENTITY_HISTORY_COMMAND);
  readDecimal(record.now_tick, 'now_tick', ENTITY_HISTORY_COMMAND);
  readCount(record.limit, 'limit', ENTITY_HISTORY_COMMAND);
  readCount(record.returned, 'returned', ENTITY_HISTORY_COMMAND);
  readBoolean(record, 'truncated', ENTITY_HISTORY_COMMAND);
  readString(record, 'coverage', ENTITY_HISTORY_COMMAND);

  const notes = readArray(record.notes, 'notes', ENTITY_HISTORY_COMMAND);
  for (const note of notes) {
    if (typeof note !== 'string') {
      throw new HistoryDecodeError(
        ENTITY_HISTORY_COMMAND + '.notes 只允许字符串，收到 ' + describe(note) + '。',
      );
    }
  }

  const rows = readArray(record.rows, 'rows', ENTITY_HISTORY_COMMAND);
  for (const row of rows) {
    decodeRow(row);
  }

  // 到这里的每个字段都逐个查过，因此这处断言是「已经验过的形状」而不是盲转。
  return record as unknown as EntityHistoryDto;
}

/** 校验一行履历；状态推导行的 `sequence` 必须是 `null` 或整数，不能缺。 */
function decodeRow(value: unknown): void {
  const where = ENTITY_HISTORY_COMMAND + '.rows[]';
  const row = requireRecord(value, where);
  readDecimal(row.tick, 'tick', where);
  if (!('sequence' in row)) {
    throw new HistoryDecodeError(where + '.sequence 缺失：状态推导行也必须显式给 null。');
  }
  if (row.sequence !== null) {
    readCount(row.sequence, 'sequence', where);
  }
  readString(row, 'kind', where);
  readString(row, 'kind_name', where);
  readString(row, 'summary', where);
  readOptionalString(row, 'place_id', where);
  readOptionalString(row, 'place_name', where);
  readString(row, 'source', where);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function requireRecord(value: unknown, where: string): Record<string, unknown> {
  if (!isRecord(value)) {
    throw new HistoryDecodeError(where + ' 应该是对象，收到 ' + describe(value) + '。');
  }
  return value;
}

function readString(record: Record<string, unknown>, field: string, where: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new HistoryDecodeError(where + '.' + field + ' 应该是字符串，收到 ' + describe(value) + '。');
  }
  return value;
}

/** 可空字符串：`null` 可以，字段缺失不行（缺字段说明宿主不是这一版）。 */
function readOptionalString(
  record: Record<string, unknown>,
  field: string,
  where: string,
): string | null {
  if (!(field in record)) {
    throw new HistoryDecodeError(where + '.' + field + ' 缺失：取不到时宿主必须显式给 null。');
  }
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new HistoryDecodeError(
      where + '.' + field + ' 应该是字符串或 null，收到 ' + describe(value) + '。',
    );
  }
  return value;
}

/** 十进制字符串（u64）：只允许数字，而且 `BigInt()` 必须能读。 */
function readDecimal(value: unknown, field: string, where: string): string {
  if (typeof value !== 'string' || !/^[0-9]+$/.test(value)) {
    throw new HistoryDecodeError(
      where + '.' + field + ' 应该是十进制字符串，收到 ' + describe(value) + '。',
    );
  }
  try {
    BigInt(value);
  } catch {
    throw new HistoryDecodeError(
      where + '.' + field + ' 不能被 BigInt() 解析，收到 ' + describe(value) + '。',
    );
  }
  return value;
}

function readCount(value: unknown, field: string, where: string): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new HistoryDecodeError(
      where + '.' + field + ' 应该是非负整数，收到 ' + describe(value) + '。',
    );
  }
  return value;
}

function readBoolean(record: Record<string, unknown>, field: string, where: string): boolean {
  const value = record[field];
  if (typeof value !== 'boolean') {
    throw new HistoryDecodeError(where + '.' + field + ' 应该是布尔值，收到 ' + describe(value) + '。');
  }
  return value;
}

function readArray(value: unknown, field: string, where: string): readonly unknown[] {
  if (!Array.isArray(value)) {
    throw new HistoryDecodeError(where + '.' + field + ' 应该是数组，收到 ' + describe(value) + '。');
  }
  return value;
}

function describe(value: unknown): string {
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  if (typeof value === 'string') return JSON.stringify(value);
  if (typeof value === 'bigint') return value.toString() + 'n';
  if (typeof value === 'object') return Array.isArray(value) ? 'array' : 'object';
  return String(value);
}
