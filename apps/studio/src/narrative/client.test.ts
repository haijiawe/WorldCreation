/**
 * 叙事读取路径的传输层（JOB-0025 §3.1/§3.2）。
 *
 * `narrative_query` 是本模块唯一说到的 command。这些测试钉住
 * 传输层可能悄悄弄错的三件事：
 *
 *   1. 请求形状——三个可选的 snake_case 字段，且被省略的
 *      `world_id`/`tick` 必须是*缺席*而不是 `null`，因为宿主
 *      反序列化 `Option<T>`，而“缺席”正是 §3.1 表达“当前世界”的方式。
 *   2. 严格解码——批次来自另一个进程，所以每个
 *      字段都要重查：JSON 的 `tick`/`sequence`/`total` 是数字（§3.2 不用
 *      投影的小数字符串），`text_hash` 是 64 位小写十六进制，
 *      `truncated`/`total` 必须与实际返回的行一致。
 *   3. 不猜——畸形 payload 会抛 `NarrativeDecodeError`；它绝不会
 *      变成空列表，因为“store 是空的”是关于
 *      世界的断言，而解码 bug 不是。
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import { invoke } from '@tauri-apps/api/core';

import {
  MAX_NARRATIVE_LIMIT,
  NARRATIVE_QUERY_COMMAND,
  NarrativeDecodeError,
  NarrativeRequestError,
  createTauriNarrativeClient,
  parseNarrativeBatch,
} from './client';

const invokeMock = vi.mocked(invoke);

const WORLD_ID = '72727272727272727272727272727272';
const TEXT_HASH = '53bd200eec0e6a1a4d8a63c0a1f43b0e3b9ee3d5c58a0e0bd0c6d0e0aed9ed00';

function wireRow(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    tick: 4_200,
    sequence: 0,
    proposal_id: 'ai-fixture-0000000000000000',
    text: 'I am simply waiting for the hunger to drop.',
    text_hash: TEXT_HASH,
    intact: true,
    ...overrides,
  };
}

function wireBatch(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    world_id: WORLD_ID,
    tick: null,
    rows: [wireRow()],
    total: 1,
    truncated: false,
    ...overrides,
  };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('narrative client / request shape', () => {
  it('sends narrative_query with snake_case options and no null keys', async () => {
    invokeMock.mockResolvedValue(wireBatch({ tick: 4_200 }));
    const batch = await createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: 4_200, limit: 5 });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    const [command, payload] = invokeMock.mock.calls[0];
    expect(command).toBe(NARRATIVE_QUERY_COMMAND);
    expect(payload).toStrictEqual({ world_id: WORLD_ID, tick: 4_200, limit: 5 });
    expect(batch.world_id).toBe(WORLD_ID);
  });

  it('omits absent options entirely so the host sees Option::None', async () => {
    invokeMock.mockResolvedValue(wireBatch({ rows: [], total: 0 }));
    await createTauriNarrativeClient().queryNarrative();

    const [, payload] = invokeMock.mock.calls[0];
    // 缺省，而非 null：`omit` 才能让宿主解析"当前打开的
    // 世界"和"整个世界"（§3.1）。发 `null` 同样会反序列化
    // 成 None，但显式 null 的 payload 会让形状对其他
    // 消费者含糊，所以客户端从不构造它。
    expect(payload).toStrictEqual({});
    expect(Object.prototype.hasOwnProperty.call(payload, 'world_id')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(payload, 'tick')).toBe(false);
    expect(Object.prototype.hasOwnProperty.call(payload, 'limit')).toBe(false);
  });

  it('keeps tick 0, which is a real tick and not an absent one', async () => {
    invokeMock.mockResolvedValue(wireBatch({ tick: 0, rows: [], total: 0 }));
    await createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: 0 });

    const [, payload] = invokeMock.mock.calls[0];
    expect(payload).toStrictEqual({ world_id: WORLD_ID, tick: 0 });
  });

  it('refuses an empty world id before touching the host', async () => {
    await expect(createTauriNarrativeClient().queryNarrative({ worldId: '   ' })).rejects.toBeInstanceOf(
      NarrativeRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a negative or non-integer tick locally', async () => {
    await expect(createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: -1 })).rejects.toBeInstanceOf(
      NarrativeRequestError,
    );
    await expect(
      createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: 1.5 }),
    ).rejects.toBeInstanceOf(NarrativeRequestError);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('narrative client / strict decoding', () => {
  it('decodes the contract shape, including a tick-scoped batch', async () => {
    invokeMock.mockResolvedValue(wireBatch({ tick: 4_200 }));
    const batch = await createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: 4_200 });

    expect(batch.tick).toBe(4_200);
    expect(batch.rows).toHaveLength(1);
    expect(batch.rows[0]).toStrictEqual({
      tick: 4_200,
      sequence: 0,
      proposal_id: 'ai-fixture-0000000000000000',
      text: 'I am simply waiting for the hunger to drop.',
      text_hash: TEXT_HASH,
      intact: true,
    });
    expect(batch.truncated).toBe(false);
  });

  it('rejects a tick that does not answer the request it was given', async () => {
    invokeMock.mockResolvedValue(wireBatch({ tick: 9 }));
    await expect(
      createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID, tick: 4_200 }),
    ).rejects.toBeInstanceOf(NarrativeDecodeError);
  });

  it('rejects a batch from another world', async () => {
    invokeMock.mockResolvedValue(wireBatch({ world_id: 'ab'.repeat(16) }));
    await expect(
      createTauriNarrativeClient().queryNarrative({ worldId: WORLD_ID }),
    ).rejects.toBeInstanceOf(NarrativeDecodeError);
  });

  it('rejects decimal-string ticks: §3.2 sends numbers', async () => {
    // 投影类 command 用十进制字符串发 u64；narrative 不这样。
    // 两者都接受就会掩盖 payload 来自哪份契约。
    expect(() => parseNarrativeBatch(wireBatch({ rows: [wireRow({ tick: '4200' })] }))).toThrow(
      NarrativeDecodeError,
    );
  });

  it('rejects an unsafe-integer tick instead of rounding it', () => {
    expect(() => parseNarrativeBatch(wireBatch({ tick: 2 ** 53, rows: [], total: 0 }))).toThrow(
      NarrativeDecodeError,
    );
  });

  it('rejects a text_hash that is not 64 lowercase hex characters', () => {
    expect(() =>
      parseNarrativeBatch(wireBatch({ rows: [wireRow({ text_hash: 'deadbeef' })] })),
    ).toThrow(NarrativeDecodeError);
    expect(() =>
      parseNarrativeBatch(wireBatch({ rows: [wireRow({ text_hash: TEXT_HASH.toUpperCase() })] })),
    ).toThrow(NarrativeDecodeError);
  });

  it('rejects empty text, which the store forbids by CHECK constraint', () => {
    expect(() => parseNarrativeBatch(wireBatch({ rows: [wireRow({ text: '' })] }))).toThrow(
      NarrativeDecodeError,
    );
  });

  it('rejects a total smaller than the rows it returned', () => {
    expect(() => parseNarrativeBatch(wireBatch({ total: 0 }))).toThrow(NarrativeDecodeError);
  });

  it('rejects a non-boolean intact flag', () => {
    expect(() => parseNarrativeBatch(wireBatch({ rows: [wireRow({ intact: 'true' })] }))).toThrow(
      NarrativeDecodeError,
    );
  });

  it('rejects a non-array rows field and a non-object batch', () => {
    expect(() => parseNarrativeBatch(wireBatch({ rows: null }))).toThrow(NarrativeDecodeError);
    expect(() => parseNarrativeBatch([])).toThrow(NarrativeDecodeError);
    expect(() => parseNarrativeBatch('nope')).toThrow(NarrativeDecodeError);
  });

  it('accepts a truncated page and reports the real total', () => {
    const rows = [wireRow({ sequence: 0 }), wireRow({ sequence: 1 })];
    const batch = parseNarrativeBatch(wireBatch({ rows, total: 3, truncated: true }));
    expect(batch.rows).toHaveLength(2);
    expect(batch.total).toBe(3);
    expect(batch.truncated).toBe(true);
  });

  it('exposes the frozen limit bounds for the host clamp', () => {
    // §3.1：默认 200，硬上限 1000。UI 只传提示值，由宿主截断。
    expect(MAX_NARRATIVE_LIMIT).toBe(1_000);
  });
});