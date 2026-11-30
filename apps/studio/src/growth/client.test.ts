/**
 * growth-journal 客户端的传输层测试。
 *
 * 这里有两件事是承重的，二者都直接针对 `invoke` 本身做了断言：
 *
 *   * 参数名是 `world_id`，snake_case，因为宿主命令带有
 *     `rename_all = "snake_case"` —— 驼峰命名的键会以「字段缺失」的形式到达；
 *   * 只有报表自身的数字自洽时才会展示。`growth_export` 保证
 *     `records_written + skipped === narrative_rows`，而面板把这些数字并排
 *     印出，所以无法满足自身算术的报表会被拒绝，而不是被渲染。
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  GROWTH_EXPORT_COMMAND,
  GrowthDecodeError,
  GrowthRequestError,
  createTauriGrowthClient,
  parseGrowthReport,
} from './client';
import {
  GROWTH_WORLD_ID,
  growthReport,
  growthReportAllSkipped,
  growthReportNoStore,
  growthReportWithRecords,
} from './fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe('growth client / the wire shape', () => {
  it('sends world_id snake_case and decodes the report', async () => {
    invokeMock.mockResolvedValue(growthReportWithRecords());

    const report = await createTauriGrowthClient().export(GROWTH_WORLD_ID);

    expect(invokeMock).toHaveBeenCalledWith(GROWTH_EXPORT_COMMAND, {
      world_id: GROWTH_WORLD_ID,
    });
    expect(report.records_written).toBe(2);
    expect(report.narrative_rows).toBe(3);
    expect(report.skipped.subject_is_not_a_being).toBe(1);
  });

  it('omits world_id entirely when there is no world, rather than sending null', async () => {
    invokeMock.mockResolvedValue(growthReport());

    await createTauriGrowthClient().export(null);

    // `Option<String>` with a present-but-null value is a decode error, and a blank string would
    // 读成真实 id——所以该键必须缺席，而不是空。
    expect(invokeMock).toHaveBeenCalledWith(GROWTH_EXPORT_COMMAND, {});
    const [, payload] = invokeMock.mock.calls[0] ?? [];
    expect(Object.keys(payload as Record<string, unknown>)).toEqual([]);
  });

  it('refuses a blank world id before invoking', async () => {
    await expect(createTauriGrowthClient().export('   ')).rejects.toBeInstanceOf(
      GrowthRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a report about a different world than the one requested', async () => {
    invokeMock.mockResolvedValue(growthReport({ world_id: 'fedcba9876543210' }));

    await expect(createTauriGrowthClient().export(GROWTH_WORLD_ID)).rejects.toThrow(
      /was requested/,
    );
  });
});

describe('growth client / the counts must be possible', () => {
  it('refuses a report whose written + skipped rows do not add up to the rows read', async () => {
    invokeMock.mockResolvedValue(
      growthReport({ records_written: 5, narrative_rows: 3, skipped: { subject_is_not_a_being: 0, other_kind: 0 } }),
    );

    await expect(createTauriGrowthClient().export(GROWTH_WORLD_ID)).rejects.toBeInstanceOf(
      GrowthDecodeError,
    );
  });

  it('refuses "there is no narrative database" when the same report claims rows', () => {
    // 缺 store 是在读任何东西之前就判定的，所以它只能是零行。一份
    // 同时说两者的报告，正是面板存在的意义所要避免的混淆。
    expect(() =>
      parseGrowthReport({ ...growthReportNoStore(), narrative_rows: 4, records_written: 4 }),
    ).toThrow(/no rows to read/);
  });

  it('accepts the two honest zero-record reports and keeps them distinguishable', () => {
    // 同样的“0 written”标题，不同原因：一个是空 store，另一个是没有 store。
    const emptyStore = parseGrowthReport(growthReport());
    const noStore = parseGrowthReport(growthReportNoStore());
    const allSkipped = parseGrowthReport(growthReportAllSkipped());

    expect(emptyStore.reason).toBeNull();
    expect(emptyStore.narrative_rows).toBe(0);
    expect(noStore.reason).toBe('narrative-store-missing');
    expect(allSkipped.reason).toBeNull();
    expect(allSkipped.narrative_rows).toBe(4);
    expect(allSkipped.records_written).toBe(0);
  });
});
