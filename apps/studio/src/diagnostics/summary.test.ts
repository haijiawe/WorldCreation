/**
 * 诊断摘要的纯文本渲染（「一键复制」的内容本身）。
 *
 * 为什么单独测这一层：摘要一旦进了剪贴板，用户手上就只剩那段文字，它必须自己说清版本、
 * 平台、开关状态和边界 —— 界面上别的块不在旁边解释。断言一段字符串，比断言 React 树的
 * 节点顺序稳得多，也直接对应「贴进 issue 之后别人会看到什么」。
 *
 * 这里刻意钉住两条容易被悄悄改坏的性质：
 *
 *   1. `u64` 计数按文本比较大小，超过 2^53 也不许走 `Number`（否则最大的那个数会排错位，
 *      而排序正是那张表唯一的用途）；
 *   2. 缺失写「宿主未提供」，不写 0、不猜值。
 */
import { afterEach, describe, expect, it } from 'vitest';

import type { CounterRow, DiagnosticsReport } from './client';
import {
  NOT_PROVIDED,
  SUMMARY_BOUNDARY,
  buildDiagnosticsSummary,
  byteFieldLabel,
  compareDecimalStrings,
  copyToClipboard,
  cpuFieldLabel,
  humanBytes,
  sortCountersDesc,
} from './summary';

function rows(pairs: readonly (readonly [string, string])[]): CounterRow[] {
  return pairs.map(([name, value]) => ({ name, value }));
}

const AT = '2026-02-03T04:05:06.000Z';

function report(overrides: Partial<DiagnosticsReport> = {}): DiagnosticsReport {
  return {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0',
    diagnostics_schema_version: 1,
    enabled: true,
    platform: 'windows',
    metrics: rows([
      ['model.calls', '3'],
      ['projection.pages', '12'],
    ]),
    operations: rows([
      ['projection.query', '9'],
      ['world.export', '30'],
    ]),
    sample: {
      platform: 'windows',
      rss_bytes: '52428800',
      handle_count: '412',
      thread_count: '18',
      cpu_time_ms: '1200',
      cpu_percent_milli: '250',
      unavailable_reason: null,
    },
    errors: [
      { code: 'INTERNAL', correlation_id: 'studio-1', source: 'projection_query', message: '旧错误' },
      { code: 'TIMEOUT', correlation_id: 'studio-2', source: 'narrative_query', message: '新错误' },
    ],
    redaction: { applied: 4, rules: ['absolute-path'] },
    ...overrides,
  };
}

/** 断言 `haystack` 里 `first` 出现在 `second` 之前（排序类断言的可读写法）。 */
function expectBefore(haystack: string, first: string, second: string): void {
  const a = haystack.indexOf(first);
  const b = haystack.indexOf(second);
  expect(a).toBeGreaterThanOrEqual(0);
  expect(b).toBeGreaterThanOrEqual(0);
  expect(a).toBeLessThan(b);
}

describe('compareDecimalStrings', () => {
  it('compares by value, not by lexicographic order', () => {
    expect(compareDecimalStrings('10', '9')).toBe(1);
    expect(compareDecimalStrings('9', '10')).toBe(-1);
    expect(compareDecimalStrings('100', '100')).toBe(0);
  });

  it('ignores leading zeros so "007" and "7" are equal', () => {
    expect(compareDecimalStrings('007', '7')).toBe(0);
    expect(compareDecimalStrings('0', '00')).toBe(0);
    expect(compareDecimalStrings('010', '9')).toBe(1);
  });

  it('stays exact beyond 2^53, where Number would silently round', () => {
    // 这两个值相差 1，用 Number 会变成同一个 double —— 那正是这张表不能用的算法。
    expect(compareDecimalStrings('18446744073709551615', '18446744073709551614')).toBe(1);
    expect(compareDecimalStrings('9007199254740993', '9007199254740992')).toBe(1);
  });
});

describe('sortCountersDesc', () => {
  it('puts the longest duration first', () => {
    const sorted = sortCountersDesc(rows([['a', '9'], ['b', '30'], ['c', '0']]));
    expect(sorted.map((row) => row.name)).toEqual(['b', 'a', 'c']);
  });

  it('breaks ties by name so the same input always renders in the same order', () => {
    const sorted = sortCountersDesc(rows([['zeta', '5'], ['alpha', '5']]));
    expect(sorted.map((row) => row.name)).toEqual(['alpha', 'zeta']);
  });

  it('does not mutate the input array', () => {
    const input = rows([['a', '1'], ['b', '2']]);
    const copy = [...input];
    sortCountersDesc(input);
    expect(input).toEqual(copy);
  });
});

describe('humanBytes / byteFieldLabel / cpuFieldLabel', () => {
  it('scales into binary units with one decimal', () => {
    expect(humanBytes('52428800')).toBe('50.0 MiB');
    expect(humanBytes('1024')).toBe('1.0 KiB');
    expect(humanBytes('1099511627776')).toBe('1.0 TiB');
  });

  it('returns null instead of a misleading number', () => {
    // 小于 1 KiB 不加换算：`0.5 KiB` 只会让读者多算一次。
    expect(humanBytes('512')).toBeNull();
    // 超过 15 位就不进 Number（2^53 安全区之外），宁可只给精确字节。
    expect(humanBytes('18446744073709551615')).toBeNull();
    expect(humanBytes('not-a-number')).toBeNull();
  });

  it('keeps the exact byte count beside the human approximation', () => {
    expect(byteFieldLabel('52428800')).toBe('52428800 字节（≈ 50.0 MiB）');
    expect(byteFieldLabel('512')).toBe('512 字节');
  });

  it('spells the CPU unit out, because "250" alone reads as 250%', () => {
    expect(cpuFieldLabel('250')).toContain('千分之一百分点');
    expect(cpuFieldLabel('250')).toContain('2.50%');
  });
});

describe('buildDiagnosticsSummary', () => {
  it('names its own source and the boundary it observes', () => {
    const text = buildDiagnosticsSummary(report(), AT);
    expect(text.startsWith('WorldCreation 诊断摘要')).toBe(true);
    expect(text).toContain(`生成时间(UTC): ${AT}`);
    expect(text).toContain('0.1.0');
    expect(text).toContain('windows');
    expect(text).toContain('诊断开关: 已开启');
    expect(text.endsWith(SUMMARY_BOUNDARY)).toBe(true);
  });

  it('orders operations by duration, not by the wire order', () => {
    const text = buildDiagnosticsSummary(report(), AT);
    expectBefore(text, '[操作耗时（按耗时降序）]', '[冻结计数器]');
    expectBefore(text, 'world.export = 30', 'projection.query = 9');
  });

  it('renders the ring newest-first and counts it', () => {
    const text = buildDiagnosticsSummary(report(), AT);
    expect(text).toContain('[最近错误（新→旧，环内共 2 条）]');
    expectBefore(text, 'TIMEOUT', 'INTERNAL');
    expect(text).toContain('1. TIMEOUT · narrative_query · correlation=studio-2');
    expect(text).toContain('新错误');
  });

  it('writes 宿主未提供 for a missing sample instead of zero', () => {
    const text = buildDiagnosticsSummary(
      report({
        sample: {
          platform: 'linux',
          rss_bytes: null,
          handle_count: null,
          thread_count: null,
          cpu_time_ms: null,
          cpu_percent_milli: null,
          unavailable_reason: 'Windows only',
        },
      }),
      AT,
    );
    expect(text).toContain(`RSS: ${NOT_PROVIDED}`);
    expect(text).toContain(`句柄数: ${NOT_PROVIDED}`);
    // 原因也要带上：一个说不出为什么缺的「不可用」等于没解释。
    expect(text).toContain('采样不可用原因: linux：Windows only');
    expect(text).not.toContain('RSS: 0');
  });

  it('renders the exact bytes of the RSS sample', () => {
    const text = buildDiagnosticsSummary(report(), AT);
    expect(text).toContain('RSS: 52428800 字节（≈ 50.0 MiB）');
  });

  it('says the ring is empty rather than printing nothing', () => {
    const text = buildDiagnosticsSummary(report({ errors: [] }), AT);
    expect(text).toContain('[最近错误（新→旧，环内共 0 条）]');
    expect(text).toContain('环内为空');
  });

  it('reports the redaction count it was given', () => {
    const text = buildDiagnosticsSummary(report(), AT);
    expect(text).toContain('已脱敏 4 处');
    expect(text).toContain('absolute-path');
  });
});

describe('copyToClipboard', () => {
  const original = Object.getOwnPropertyDescriptor(navigator, 'clipboard');

  afterEach(() => {
    if (original === undefined) {
      delete (navigator as { clipboard?: unknown }).clipboard;
    } else {
      Object.defineProperty(navigator, 'clipboard', original);
    }
  });

  function stubClipboard(value: unknown): void {
    Object.defineProperty(navigator, 'clipboard', { value, configurable: true });
  }

  it('writes the text and reports "copied"', async () => {
    const written: string[] = [];
    stubClipboard({
      writeText: async (text: string) => {
        written.push(text);
      },
    });

    await expect(copyToClipboard('要复制的内容')).resolves.toBe('copied');
    expect(written).toEqual(['要复制的内容']);
  });

  it('falls back to "manual" when the webview has no clipboard', async () => {
    stubClipboard(undefined);
    await expect(copyToClipboard('x')).resolves.toBe('manual');
  });

  it('falls back to "manual" when writeText rejects instead of pretending it worked', async () => {
    stubClipboard({
      writeText: async () => {
        throw new Error('clipboard is not allowed in this context');
      },
    });
    await expect(copyToClipboard('x')).resolves.toBe('manual');
  });
});
