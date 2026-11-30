/**
 * `player_command`（R31）的传输层：向当前世界提交一条玩家命令，并读回裁决。
 *
 * # 为什么命令 ID 由界面生成
 *
 * 幂等键是调用方的责任：重试同一条命令必须复用同一个 ID，宿主才会把第二次
 * 提交识别成同一条输入。界面因此生成一次、在同一份表单上复用，而不是每次点击
 * 都造一个新的。
 *
 * # 为什么只接受 `ACCEPTED` 才算成功
 *
 * 命令在被接受时只排队：它要到下一次 `advance_world` 才写进世界。拒绝码是
 * 稳定契约的一部分（`docs/05`），面板照原样显示，不翻译成不同的词。
 */
import { invoke } from '@tauri-apps/api/core';

/** 已注册的命令名；`apps/studio/src-tauri/src/lib.rs` 中的测试固定了它。 */
export const PLAYER_COMMAND = 'player_command';

/** 三条命令的线路名，与 `world_domain::command` 的常量一致。 */
export type CommandKind = 'set_market_tax' | 'treasury_grant' | 'order_being';

/** 界面上可选的命令，按宿主注册的顺序。 */
export const COMMAND_KINDS: readonly CommandKind[] = [
  'set_market_tax',
  'treasury_grant',
  'order_being',
];

/** 三条命令各自接受的一个意图名。 */
export const BEING_INTENTS: readonly string[] = ['idle', 'forage', 'rest', 'move', 'socialize'];

/** 与 `world_domain::MAX_TAX_BP` 一致。 */
export const MAX_TAX_BP = 10_000;

/** 一次提交的请求，字段名就是线路名。 */
export interface PlayerCommandRequest {
  /** 目标世界；宿主会用会话解析出的世界覆盖它，但字段本身是必填的。 */
  readonly world_id: string;
  /** 幂等键，由界面生成。 */
  readonly command_id: string;
  readonly kind: CommandKind;
  readonly location?: string;
  readonly tax_bp?: number;
  readonly being?: string;
  readonly amount?: number;
  readonly intent?: string;
}

/** 宿主的裁决。 */
export interface PlayerCommandResult {
  readonly command_id: string;
  readonly kind: string;
  /** `ACCEPTED` 或某个拒绝码。 */
  readonly code: string;
  readonly accepted: boolean;
  readonly detail: string;
  readonly tick: number;
  readonly revision: number;
  readonly commands_applied: number;
  readonly commands_rejected: number;
}

/** 回执不满足宿主自己的契约。永远不是用户错误。 */
export class CommandDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CommandDecodeError';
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
  return typeof value;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new CommandDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, what: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new CommandDecodeError(`${what}.${field} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readCount(record: Record<string, unknown>, field: string, what: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new CommandDecodeError(
      `${what}.${field} must be a non-negative safe integer, got ${describe(value)}`,
    );
  }
  return value;
}

/** 严格解码一份回执；任何不满足字段约束的回执都不能当结果展示。 */
export function parsePlayerCommandResult(value: unknown): PlayerCommandResult {
  const what = PLAYER_COMMAND;
  const record = requireRecord(value, what);
  const accepted = record['accepted'];
  if (typeof accepted !== 'boolean') {
    throw new CommandDecodeError(`${what}.accepted must be a boolean, got ${describe(accepted)}`);
  }
  const code = readString(record, 'code', what);
  if (accepted && code !== 'ACCEPTED') {
    throw new CommandDecodeError(
      `${what} reports accepted=true with code ${JSON.stringify(code)}; ` +
        'only ACCEPTED marks an accepted command',
    );
  }
  if (!accepted && code === 'ACCEPTED') {
    throw new CommandDecodeError(
      `${what} reports accepted=false with code ACCEPTED; the two fields disagree`,
    );
  }
  return {
    command_id: readString(record, 'command_id', what),
    kind: readString(record, 'kind', what),
    code,
    accepted,
    detail: readString(record, 'detail', what),
    tick: readCount(record, 'tick', what),
    revision: readCount(record, 'revision', what),
    commands_applied: readCount(record, 'commands_applied', what),
    commands_rejected: readCount(record, 'commands_rejected', what),
  };
}

/** 依赖注入接缝：测试传桩，应用传 Tauri 客户端。 */
export interface PlayerCommandClient {
  submit(request: PlayerCommandRequest): Promise<PlayerCommandResult>;
}

/** 生产客户端：一次 `invoke`，严格解码，并校验宿主回显的是同一条命令。 */
export function createTauriPlayerCommandClient(): PlayerCommandClient {
  return {
    async submit(request) {
      const raw = await invoke<unknown>(PLAYER_COMMAND, {
        world_id: request.world_id,
        request,
      });
      const result = parsePlayerCommandResult(raw);
      if (result.command_id !== request.command_id) {
        throw new CommandDecodeError(
          `${PLAYER_COMMAND} answered for command ${JSON.stringify(result.command_id)} but ` +
            `${JSON.stringify(request.command_id)} was submitted`,
        );
      }
      return result;
    },
  };
}

/** 对桩客户端的一次已记录调用。 */
export interface PlayerCommandCall {
  readonly request: PlayerCommandRequest;
}

/** 行为像真实客户端的桩：回执走同一个解析器，假回执会在测试里失败。 */
export function createStubPlayerCommandClient(data: {
  readonly results?: readonly PlayerCommandResult[];
  readonly error?: unknown;
}): PlayerCommandClient & { readonly calls: readonly PlayerCommandCall[] } {
  const results = data.results ?? [];
  const calls: PlayerCommandCall[] = [];
  return {
    calls,
    async submit(request) {
      calls.push({ request });
      if (data.error !== undefined) {
        throw data.error;
      }
      const chosen = results[Math.min(calls.length - 1, results.length - 1)];
      if (chosen === undefined) {
        throw new Error('createStubPlayerCommandClient: no result for this call');
      }
      return parsePlayerCommandResult(chosen);
    },
  };
}
