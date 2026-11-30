/**
 * `growth_export`（JOB-0063）的传输层：导出一个世界的成长日志并
 * 如实报告返回了什么。
 *
 * # 本地 DTO，而非生成的绑定
 *
 * `GrowthExportReport` 是宿主内部类型：生成的
 * `packages/contracts/src/generated/bindings.ts` 基于一份冻结的 63 类型清单构建，
 * 该清单故意排除了它。因此本文件声明自己的 interface，做法与
 * `apps/studio/src/transfer/WorldTransferPanel.tsx` 为 `WorldCardReport` 所做的一样。生成文件
 * 不被编辑也不被重新生成。
 *
 * # 线上使用 snake_case
 *
 * 宿主命令是 `#[tauri::command(rename_all = "snake_case")]`，因此参数是
 * `world_id`，不是 `worldId`。camelCase 的键不会明确报错：它会作为缺失
 * 参数抵达，宿主回答 `INVALID_ARGUMENT`。为此这里的每个请求对象都按线上拼写
 * 冻结并命名。
 *
 * # 为什么在这里校验算术
 *
 * `crates/app-api/src/growth.rs:211-232` 保证
 * `records_written + skipped.subject_is_not_a_being + skipped.other_kind === narrative_rows`：每一条
 * 叙事行要么成为一行日志，要么落入某个跳过桶。面板会把这些
 * 数字并排打印，所以一旦它们不再对得上，诚实的做法是
 * 拒绝这份报告，而不是渲染一组自相矛盾的计数。同样的
 * 理由覆盖 `narrative-store-missing`：该 reason 只在存储文件
 * 缺席时产生，那意味着零行，也就意味着三个计数全为零。一份既声称
 * 「没有叙事数据库」又报告了已写入记录的报告，不是该展示的报告。
 */
import { invoke } from '@tauri-apps/api/core';

import { NARRATIVE_QUERY_COMMAND, parseNarrativeBatch, type NarrativeBatch } from '../narrative/client';

import { SAMPLE_PAGE_LIMIT } from './samples';

/** 注册的命令名；`apps/studio/src-tauri/src/lib.rs` 中的测试钉住该集合。 */
export const GROWTH_EXPORT_COMMAND = 'growth_export';

/** 宿主用于正常、非错误答复的唯一 `reason`。 */
export const REASON_NARRATIVE_STORE_MISSING = 'narrative-store-missing';

/** 该导出唯一的写入失败上的 `details.reason`。 */
export const REASON_GROWTH_DIR_UNWRITABLE = 'growth-dir-unwritable';

/** 按桶统计的跳过数，使用宿主自己的字段名。 */
export interface GrowthSkipped {
  /** 主体不是 being 的行（例如 creature，或世界已不再拥有的 id）。 */
  readonly subject_is_not_a_being: number;
  /** 因任何其他原因跳过的行。由宿主保留；目前恒为零。 */
  readonly other_kind: number;
}

/**
 * `growth_export` 答复了什么。
 *
 * 字段名即线上名：`journal_path` 是宿主实际写出的路径，面板
 * 原样打印它，因为用户可能需要打开它。
 */
export interface GrowthExportReport {
  readonly world_id: string;
  readonly world_name: string;
  readonly journal_path: string;
  readonly names_path: string;
  readonly records_written: number;
  readonly narrative_rows: number;
  readonly skipped: GrowthSkipped;
  /** 世界从未叙事时为 `narrative-store-missing`，否则为 null。 */
  readonly reason: string | null;
}

/** 依赖注入的接缝：测试传入桩，应用传入 Tauri 客户端。 */
export interface GrowthClient {
  /**
   * 导出 `worldId` 的日志。
   *
   * `worldId === null` 让宿主自行解析焦点世界；面板总是传入
   * 具体 id，因为它只存在于某个已选世界之内。
   */
  export(worldId: string | null): Promise<GrowthExportReport>;
  /**
   * 可选：读一页叙事行，给「样本流」当数据来源。
   *
   * 为什么是可选方法：宿主**没有**“按样本读成长档案”的命令（命令表只有 `growth_export`，
   * `apps/studio/src-tauri/src/lib.rs:203`），所以这一页只能用已注册的 `narrative_query`
   * （`lib.rs:181`）去读同一份叙事库。做成可选而不是必需，是为了不逼着每个注入的 client
   * （包括既有的测试 stub 与 `WorldPage` 的默认 client）都实现它——没有这个方法时面板显示
   * “这个宿主不提供逐样本读取”，而不是假装有。
   */
  readonly readSamples?: (worldId: string | null, limit?: number) => Promise<NarrativeBatch>;
}

/** 解码出的值不满足宿主自己的契约。绝不是用户错误。 */
export class GrowthDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'GrowthDecodeError';
  }
}

/** 请求无法构建，因此什么都没发送。绝不是宿主答复。 */
export class GrowthRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'GrowthRequestError';
  }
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

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new GrowthDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, what: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new GrowthDecodeError(`${what}.${field} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  field: string,
  what: string,
): string | null {
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new GrowthDecodeError(
      `${what}.${field} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

/** u64 计数：非负安全整数。浮点与负数都是契约违规。 */
function readCount(record: Record<string, unknown>, field: string, what: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new GrowthDecodeError(
      `${what}.${field} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * 解码一份 `GrowthExportReport`，检查宿主所保证的不变量。
 *
 * 这是刻意严格的。面板的全部职责就是告诉用户发生了什么，所以一份
 * 数字不可能同时为真的报告绝不能变成屏幕上的文字。
 */
export function parseGrowthReport(value: unknown): GrowthExportReport {
  const what = 'growth_export';
  const record = requireRecord(value, what);

  const skipped = requireRecord(record['skipped'], `${what}.skipped`);
  const report: GrowthExportReport = {
    world_id: readString(record, 'world_id', what),
    world_name: readString(record, 'world_name', what),
    journal_path: readString(record, 'journal_path', what),
    names_path: readString(record, 'names_path', what),
    records_written: readCount(record, 'records_written', what),
    narrative_rows: readCount(record, 'narrative_rows', what),
    skipped: {
      subject_is_not_a_being: readCount(
        skipped,
        'subject_is_not_a_being',
        `${what}.skipped`,
      ),
      other_kind: readCount(skipped, 'other_kind', `${what}.skipped`),
    },
    reason: readNullableString(record, 'reason', what),
  };

  // 每条叙事行要么被写入，要么恰好落入一个跳过桶。若此式不
  // 成立，计数行就会自相矛盾，这比错误卡片更糟。
  const accounted =
    report.records_written +
    report.skipped.subject_is_not_a_being +
    report.skipped.other_kind;
  if (accounted !== report.narrative_rows) {
    throw new GrowthDecodeError(
      `${what} is internally inconsistent: records_written (${report.records_written}) + ` +
        `skipped.subject_is_not_a_being (${report.skipped.subject_is_not_a_being}) + ` +
        `skipped.other_kind (${report.skipped.other_kind}) = ${accounted}, but ` +
        `narrative_rows is ${report.narrative_rows}`,
    );
  }

  // `narrative-store-missing` 只在旁路文件缺席时产生，因此它只
  // 可能伴随零行和零写入。一份既说「没有数据库」又
  // 「写入了 40 条记录」的报告，正是本面板要防止的混乱。
  if (report.reason === REASON_NARRATIVE_STORE_MISSING && report.narrative_rows !== 0) {
    throw new GrowthDecodeError(
      `${what} says reason = ${REASON_NARRATIVE_STORE_MISSING} but reports ` +
        `${report.narrative_rows} narrative rows; a missing store has no rows to read`,
    );
  }

  return report;
}

/**
 * 生产环境客户端：一次 `invoke`，然后严格解码。
 *
 * 没有世界时省略 `world_id` 而不是发送 null，与宿主的
 * `Option<String>` 对应：存在但为空的字符串会被读作真实 id。
 */
export function createTauriGrowthClient(): GrowthClient {
  return {
    async export(worldId) {
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new GrowthRequestError(
            `growth_export needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      const raw = await invoke<unknown>(GROWTH_EXPORT_COMMAND, request);
      const report = parseGrowthReport(raw);
      // 回显检查：宿主必须导出被请求的那个世界，否则下面打印的
      // 路径属于另一个世界，而不是屏幕上这个。
      if (worldId !== null && report.world_id !== worldId) {
        throw new GrowthDecodeError(
          `growth_export answered for world ${JSON.stringify(report.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return report;
    },
    async readSamples(worldId, limit = SAMPLE_PAGE_LIMIT) {
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new GrowthRequestError(
            `readSamples needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      if (!Number.isSafeInteger(limit) || limit < 0) {
        throw new GrowthRequestError(
          `readSamples needs a non-negative integer limit, got ${describe(limit)}`,
        );
      }
      request['limit'] = limit;

      const raw = await invoke<unknown>(NARRATIVE_QUERY_COMMAND, request);
      const batch = parseNarrativeBatch(raw);
      // 回声检查：读回来的必须是被要求的世界，否则这一页样本属于另一个世界。
      if (worldId !== null && batch.world_id !== worldId) {
        throw new GrowthDecodeError(
          `narrative_query answered for world ${JSON.stringify(batch.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return batch;
    },
  };
}

/** 测试可以注入的东西。刻意收窄：不提供测试未要求的行为。 */
export interface StubGrowthData {
  /** 用于答复的报告，按调用顺序排列。最后一份会重复使用。 */
  readonly reports?: readonly GrowthExportReport[];
  /** 用来替代答复而抛出的值。 */
  readonly error?: unknown;
  /**
   * 样本流要读的叙事批次，按调用顺序，最后一个重复。
   *
   * 只有给了 `samples` 或 `sampleError` 时，stub 才带 `readSamples`——这样“宿主不提供逐样本读取”
   * 这条分支也能被测试到，而不是被一个永远存在的方法掩盖。
   */
  readonly samples?: readonly NarrativeBatch[];
  /** `readSamples` 抛出的值。 */
  readonly sampleError?: unknown;
}

/**
 * 一个行为与真实客户端一致的桩客户端：它经由同一解析器校验，并抛出错误
 * 而不是凭空造出一份报告。
 */
export function createStubGrowthClient(data: StubGrowthData): GrowthClient & {
  readonly calls: readonly (string | null)[];
  readonly sampleCalls: readonly (string | null)[];
} {
  const reports = data.reports ?? [];
  const samples = data.samples ?? [];
  const calls: (string | null)[] = [];
  const sampleCalls: (string | null)[] = [];

  const client: GrowthClient & {
    readonly calls: readonly (string | null)[];
    readonly sampleCalls: readonly (string | null)[];
  } = {
    calls,
    sampleCalls,
    async export(worldId) {
      calls.push(worldId);
      if (data.error !== undefined) {
        throw data.error;
      }
      if (reports.length === 0) {
        throw new GrowthRequestError(
          'createStubGrowthClient: export needs at least one report (or an error) in its data',
        );
      }
      const index = Math.min(calls.length - 1, reports.length - 1);
      const chosen = reports[index];
      if (chosen === undefined) {
        throw new GrowthRequestError('createStubGrowthClient: no report for this call');
      }
      // 经由解析器往返，使无法从线上得来的 fixture 在测试中
      // 失败，而不是让真实客户端本会拒绝的报告通过。
      return parseGrowthReport(chosen);
    },
    // 只有数据里明确给了样本（或样本错误）才提供这个方法：可选能力必须能被“没有”测到。
    // 用条件展开而不是事后赋值，是因为 `GrowthClient.readSamples` 是 readonly 属性。
    ...(data.samples === undefined && data.sampleError === undefined
      ? {}
      : {
          async readSamples(worldId: string | null) {
            sampleCalls.push(worldId);
            if (data.sampleError !== undefined) {
              throw data.sampleError;
            }
            if (samples.length === 0) {
              throw new GrowthRequestError(
                'createStubGrowthClient: readSamples needs at least one batch (or a sampleError) in its data',
              );
            }
            const index = Math.min(sampleCalls.length - 1, samples.length - 1);
            const chosen = samples[index];
            if (chosen === undefined) {
              throw new GrowthRequestError('createStubGrowthClient: no sample batch for this call');
            }
            // 同样往返一次解析器：fixture 若不能真的过关，这里就该失败。
            return parseNarrativeBatch(chosen);
          },
        }),
  };

  return client;
}
