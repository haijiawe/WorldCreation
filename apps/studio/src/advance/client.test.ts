/**
 * advance 客户端的传输测试。
 *
 * 三件事是承重的，且三件都直接针对 `invoke` 本身断言：
 *
 *   * 参数是 `world_id` 与 `ticks`，snake_case，因为宿主命令带
 *     `rename_all = "snake_case"`——驼峰键会以参数缺失的形式到达；
 *   * 只有报告自身的数字自洽才展示它：时钟没有倒走，
 *     调用没有跑超过它接受的 tick 数，且两个 tick 值都精确通过了 JSON；
 *   * 不可能的 tick 数在往返*之前*就被拒绝，所以世界不会被
 *     一次客户端随后会拒绝其结果的操作推进。
 *
 * 最后一条正是范围检查既在客户端、也在宿主的原因：客户端
 * 即将拒绝的请求，绝不能到达会写入的命令。
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  ADVANCE_MAX_TICKS,
  ADVANCE_WORLD_COMMAND,
  AdvanceDecodeError,
  AdvanceRequestError,
  createTauriAdvanceClient,
  parseAdvanceReport,
  ticksRun,
} from './client';
import {
  ADVANCE_STATE_HASH,
  ADVANCE_WORLD_ID,
  advanceReport,
  advanceReportLater,
  advanceReportOneTick,
  advanceReportPartial,
} from './fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe('advance client / the wire shape', () => {
  it('sends world_id and ticks snake_case and decodes the report', async () => {
    invokeMock.mockResolvedValue(advanceReport());

    const report = await createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, 100);

    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, {
      world_id: ADVANCE_WORLD_ID,
      ticks: 100,
    });
    expect(report.from_tick).toBe('0');
    expect(report.to_tick).toBe('100');
    expect(report.events).toBe(137);
    expect(report.state_hash).toBe(ADVANCE_STATE_HASH);
  });

  it('omits world_id when there is no world, but always sends ticks', async () => {
    invokeMock.mockResolvedValue(advanceReport());

    await createTauriAdvanceClient().advance(null, 10);

    // `Option<String>` with a present-but-null value is a decode error, and a blank string would
    // 读成真实 id——所以该键必须缺席。`ticks` 没有这样的逃生口。
    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, { ticks: 10 });
    const [, payload] = invokeMock.mock.calls[0] ?? [];
    expect(Object.keys(payload as Record<string, unknown>)).toEqual(['ticks']);
  });

  it('refuses a tick count outside 1..=max before invoking', async () => {
    const client = createTauriAdvanceClient();

    // 其中每一个都是宿主会用 INVALID_ARGUMENT 拒绝的请求。在这里拒绝它
    // 意味着写命令根本不会被调用。
    await expect(client.advance(ADVANCE_WORLD_ID, 0)).rejects.toBeInstanceOf(AdvanceRequestError);
    await expect(
      client.advance(ADVANCE_WORLD_ID, ADVANCE_MAX_TICKS + 1),
    ).rejects.toBeInstanceOf(AdvanceRequestError);
    await expect(client.advance(ADVANCE_WORLD_ID, 1.5)).rejects.toBeInstanceOf(
      AdvanceRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('accepts the cap itself', async () => {
    invokeMock.mockResolvedValue(advanceReport({ to_tick: '1000' }));

    await createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, ADVANCE_MAX_TICKS);

    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, {
      world_id: ADVANCE_WORLD_ID,
      ticks: 1000,
    });
  });

  it('refuses a blank world id before invoking', async () => {
    await expect(createTauriAdvanceClient().advance('   ', 5)).rejects.toBeInstanceOf(
      AdvanceRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a report about a different world than the one requested', async () => {
    invokeMock.mockResolvedValue(advanceReport({ world_id: 'fedcba9876543210fedcba9876543210' }));

    await expect(createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, 100)).rejects.toBeInstanceOf(
      AdvanceDecodeError,
    );
  });
});

describe('advance client / the report must be possible', () => {
  it('refuses a clock that runs backwards', () => {
    // to_tick < from_tick would be printed as "advanced", so it is refused instead.
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '100', to_tick: '99' }))).toThrow(
      /backwards/,
    );
  });

  it('refuses a report that claims more ticks ran than one call accepts', () => {
    expect(() =>
      parseAdvanceReport(advanceReport({ from_tick: '0', to_tick: String(ADVANCE_MAX_TICKS + 1) })),
    ).toThrow(/at most/);
  });

  it('refuses a tick string that a JSON number cannot hold exactly', () => {
    // 2^53 + 1 可以作为 u64 表示，但不是 JavaScript 数字：解析它会让它
    // 静默舍入到 2^53，并打印一个世界从未停留过的 tick。
    expect(() =>
      parseAdvanceReport(advanceReport({ from_tick: '0', to_tick: '9007199254740993' })),
    ).toThrow(/not exactly representable/);
  });

  it('refuses tick strings with sign or padding', () => {
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '+0' }))).toThrow(/decimal u64/);
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '007' }))).toThrow(/decimal u64/);
  });

  it('refuses a hash or world id of the wrong shape', () => {
    expect(() => parseAdvanceReport(advanceReport({ state_hash: 'abc' }))).toThrow(/64 lowercase/);
    expect(() => parseAdvanceReport(advanceReport({ world_id: '5b' }))).toThrow(/32 lowercase/);
    expect(() =>
      parseAdvanceReport(advanceReport({ state_hash: ADVANCE_STATE_HASH.toUpperCase() })),
    ).toThrow(/lowercase/);
  });

  it('refuses negative or fractional counters', () => {
    expect(() => parseAdvanceReport(advanceReport({ events: -1 }))).toThrow(/non-negative/);
    expect(() => parseAdvanceReport(advanceReport({ elapsed_ms: 1.5 }))).toThrow(/safe integer/);
  });

  it('accepts a complete advance, a one-tick advance and a deadline-truncated one alike', () => {
    // 三个都是成功；只有第三个描述的工作量少于请求的。
    expect(ticksRun(parseAdvanceReport(advanceReport()))).toBe(100);
    expect(ticksRun(parseAdvanceReport(advanceReportOneTick()))).toBe(1);
    expect(ticksRun(parseAdvanceReport(advanceReportPartial()))).toBe(61);
  });

  it('keeps two advances from the same world distinguishable by tick and hash', () => {
    const first = parseAdvanceReport(advanceReport());
    const second = parseAdvanceReport(advanceReportLater());

    expect(first.to_tick).toBe('100');
    expect(second.to_tick).toBe('200');
    expect(first.state_hash).not.toBe(second.state_hash);
  });
});
