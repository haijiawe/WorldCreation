/**
 * `advance_world`（JOB-0064）的传输层：在一个世界上跑 tick，并报告它现在
 * stands.
 *
 * # 本地 DTO，而不是生成的绑定
 *
 * `AdvanceReport` 是宿主内部类型：生成的
 * `packages/contracts/src/generated/bindings.ts` 由一份冻结的 63 类型清单生成，
 * 该清单刻意排除了它，正如排除 `GrowthExportReport` 一样。本文件
 * 声明自己的接口，而不是编辑或重新生成生成文件。
 *
 * # 线路上是 snake_case
 *
 * 宿主 command 是 `#[tauri::command(rename_all = "snake_case")]`，所以参数名是
 * `world_id` 和 `ticks`。camelCase 键不会响亮失败 —— 它会作为缺失参数到达，
 * 宿主回答 `INVALID_ARGUMENT` —— 所以下面的请求对象按线路名命名。
 * spelling.
 *
 * # 为什么报告要校验而不是信任
 *
 * 这是唯一*写入*的 command，它的报告是 UI 关于是否动过的唯一证据。
 * 一份报告要可显示，三条主张必须成立：
 *
 *   * `to_tick >= from_tick`，且差值至多 `ADVANCE_MAX_TICKS` —— 该 command
 *     不可能跑了比它接受更多的 tick；
 *   * 两个 tick 和哈希都格式良好（十进制 `u64`、32 位 / 64 位小写十六进制）——
 *     畸形的 id 或哈希会被渲染成其他 command 从未产出的文本；
 *   * tick 是安全整数 —— 超过 2^53 的 `u64` 经 `JSON.parse` 到达时已经
 *     丢了精度，而悄悄变值的 tick 比一次拒绝更糟。
 *
 * 任何一条不成立的报告变成 `AdvanceDecodeError`，那是契约 bug，不是
 * 用户状况。面板照实说明，而不是画一个看似合理的 tick。
 */
import { invoke } from '@tauri-apps/api/core';

/** 已注册的命令名；`apps/studio/src-tauri/src/lib.rs` 中的测试固定了这组名字。 */
export const ADVANCE_WORLD_COMMAND = 'advance_world';

/**
 * 一次调用接受的最多 tick 数，与 `app_api::advance::ADVANCE_MAX_TICKS` 一致。
 *
 * 刻意重复：面板提供的步长与宿主接受的一致，而 UI 若提供一个
 * 宿主拒绝的步长，会产生用户本可避免的失败。
 */
export const ADVANCE_MAX_TICKS = 1000;

/** 请求超过上限时宿主附带的 `details.reason`。 */
export const REASON_ADVANCE_TOO_MANY_TICKS = 'advance_too_many_ticks';

/** 请求推进零个 tick 时宿主附带的 `details.reason`。 */
export const REASON_ADVANCE_NOTHING_TO_DO = 'advance_zero_ticks';

/**
 * `advance_world` 回答的内容。
 *
 * 字段名就是线路名。两个 tick 都是十进制字符串，理由同
 * `WorldOverviewRow.tick`：超过 2^53 的 `u64` 作为数字无法挺过 `JSON.parse`。
 */
export interface AdvanceReport {
  /** 被推进的世界，32 位小写十六进制。 */
  readonly world_id: string;
  /** 本次调用之前世界所处的 tick，为十进制字符串。 */
  readonly from_tick: string;
  /** 它现在所处的 tick，为十进制字符串。 */
  readonly to_tick: string;
  /** 本次调用所跑的 tick 追加的 event。 */
  readonly events: number;
  /** 本次调用推进时钟所花的墙钟毫秒，包含那一次保存。 */
  readonly elapsed_ms: number;
  /** 推进之后世界的状态哈希，64 个小写十六进制字符。 */
  readonly state_hash: string;
}

/** 依赖注入接缝：测试传入桩，应用传入 Tauri 客户端。 */
export interface AdvanceClient {
  /**
   * 在 `worldId` 上跑 `ticks` 个 tick。
   *
   * `worldId === null` 让宿主推进屏幕上的世界；面板总是传具体 id，
   * 因为它只存在于一个被选中的世界内。
   */
  advance(worldId: string | null, ticks: number): Promise<AdvanceReport>;
}

/** 解码出的值未满足宿主自身的契约。永远不是用户错误。 */
export class AdvanceDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AdvanceDecodeError';
  }
}

/** 请求无法构造，因此什么都没发出。永远不是宿主答复。 */
export class AdvanceRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AdvanceRequestError';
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
    throw new AdvanceDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, what: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new AdvanceDecodeError(`${what}.${field} must be a string, got ${describe(value)}`);
  }
  return value;
}

/** 非负安全整数（经受住 JSON 的 `u64` 计数或耗时）。 */
function readCount(record: Record<string, unknown>, field: string, what: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * 以十进制字符串表示的 `u64`，按其表示的数字返回。
 *
 * 字符串是线路形态；数字是面板比较和打印所用。无法精确持有的值
 * 被拒绝而不是舍入。
 */
function readTick(record: Record<string, unknown>, field: string, what: string): number {
  const text = readString(record, field, what);
  if (!/^(0|[1-9][0-9]*)$/.test(text)) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be a decimal u64 string without sign or padding, got ` +
        JSON.stringify(text),
    );
  }
  const value = Number(text);
  if (!Number.isSafeInteger(value)) {
    throw new AdvanceDecodeError(
      `${what}.${field} is ${JSON.stringify(text)}, which is not exactly representable as a ` +
        'JavaScript number; refusing to report a rounded tick',
    );
  }
  return value;
}

/** 恰好 `length` 位的小写十六进制。 */
function readHex(value: string, field: string, what: string, length: number): string {
  if (value.length !== length || !/^[0-9a-f]+$/.test(value)) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be ${length} lowercase hex digits, got ${JSON.stringify(value)}`,
    );
  }
  return value;
}

/**
 * 解码一个 `AdvanceReport`，检查宿主保证的不变量。
 *
 * 刻意严格：屏幕上的数字是用户对一次已发生在磁盘上的写入
 * 的唯一记录。
 */
export function parseAdvanceReport(value: unknown): AdvanceReport {
  const what = ADVANCE_WORLD_COMMAND;
  const record = requireRecord(value, what);

  const worldId = readHex(readString(record, 'world_id', what), 'world_id', what, 32);
  const fromTick = readTick(record, 'from_tick', what);
  const toTick = readTick(record, 'to_tick', what);
  const stateHash = readHex(readString(record, 'state_hash', what), 'state_hash', what, 64);

  if (toTick < fromTick) {
    throw new AdvanceDecodeError(
      `${what} reports to_tick (${toTick}) below from_tick (${fromTick}); a clock that runs ` +
        'backwards is not a report to display',
    );
  }
  const ran = toTick - fromTick;
  if (ran > ADVANCE_MAX_TICKS) {
    throw new AdvanceDecodeError(
      `${what} reports ${ran} ticks ran, but one call accepts at most ${ADVANCE_MAX_TICKS}`,
    );
  }

  return {
    world_id: worldId,
    from_tick: String(fromTick),
    to_tick: String(toTick),
    events: readCount(record, 'events', what),
    elapsed_ms: readCount(record, 'elapsed_ms', what),
    state_hash: stateHash,
  };
}

/**
 * 报告说实际跑了多少个 tick。
 *
 * 等于请求数，除非宿主的截止时间提前停止了循环 —— 那是
 * 面板不得不加限定地说"完成"的唯一情形。
 */
export function ticksRun(report: AdvanceReport): number {
  return Number(report.to_tick) - Number(report.from_tick);
}

/**
 * 生产客户端：一次 `invoke`，然后严格解码。
 *
 * 没有世界时 `world_id` 是省略而不是传 null，与宿主的
 * `Option<String>` 一致：一个存在但空的字符串会被读成真实 id。
 */
export function createTauriAdvanceClient(): AdvanceClient {
  return {
    async advance(worldId, ticks) {
      if (!Number.isSafeInteger(ticks) || ticks < 1 || ticks > ADVANCE_MAX_TICKS) {
        throw new AdvanceRequestError(
          `advance_world needs a whole tick count in 1..=${ADVANCE_MAX_TICKS}, got ` +
            describe(ticks),
        );
      }
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new AdvanceRequestError(
            `advance_world needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      request['ticks'] = ticks;

      const raw = await invoke<unknown>(ADVANCE_WORLD_COMMAND, request);
      const report = parseAdvanceReport(raw);
      // 回声检查：宿主必须推进了所请求的那个世界，否则下面打印的 tick
      // 属于屏幕之外的另一个世界。
      if (worldId !== null && report.world_id !== worldId) {
        throw new AdvanceDecodeError(
          `advance_world answered for world ${JSON.stringify(report.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return report;
    },
  };
}

/** 测试能注入的内容。刻意收窄：不提供测试未要求的行为。 */
export interface StubAdvanceData {
  /** 按调用顺序作答的 report；最后一个会重复使用。 */
  readonly reports?: readonly AdvanceReport[];
  /** 用来抛出以代替作答的值。 */
  readonly error?: unknown;
}

/** 对桩客户端的一次已记录调用。 */
export interface AdvanceCall {
  readonly worldId: string | null;
  readonly ticks: number;
}

/**
 * 行为像真实客户端的桩客户端：它走同一个解析器校验，失败即抛，
 * 而不是凭空造一份报告。
 */
export function createStubAdvanceClient(data: StubAdvanceData): AdvanceClient & {
  readonly calls: readonly AdvanceCall[];
} {
  const reports = data.reports ?? [];
  const calls: AdvanceCall[] = [];

  return {
    calls,
    async advance(worldId, ticks) {
      calls.push({ worldId, ticks });
      if (data.error !== undefined) {
        throw data.error;
      }
      if (reports.length === 0) {
        throw new AdvanceRequestError(
          'createStubAdvanceClient: advance needs at least one report (or an error) in its data',
        );
      }
      const index = Math.min(calls.length - 1, reports.length - 1);
      const chosen = reports[index];
      if (chosen === undefined) {
        throw new AdvanceRequestError('createStubAdvanceClient: no report for this call');
      }
      // 经解析器往返，使不可能来自线路的 fixture 在测试中失败，
      // 而不是让真实客户端本会拒绝的报告通过。
      return parseAdvanceReport(chosen);
    },
  };
}
