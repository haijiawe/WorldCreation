/**
 * 诊断摘要的纯文本渲染（「一键复制为文本」，便于贴进 issue）。
 *
 * 为什么要一个独立的纯函数：摘要进剪贴板之后，用户手上就只剩这段文字了，所以它必须
 * 自己说清来源与边界（哪个版本、哪个平台、开关状态、不含用户正文），而不是依赖界面
 * 上别的块在旁边解释。同时它是可测的 —— 断言一段文本比断言 React 树的顺序稳得多。
 *
 * 两条克制：
 *
 *   1. **不重新计算任何数字**。计数器、耗时、采样都按宿主给的十进制字符串原样写入；
 *      人类可读的大小（`≈ 50.0 MiB`）只是附加，精确字节永远在旁边。
 *   2. **缺失写「宿主未提供」**，绝不写 0 或猜测值 —— 那段文字会被当成证据引用。
 */
import type { CounterRow, DiagnosticsReport } from './client';

/** 摘要末尾固定的一句边界声明，与面板 footer 同一口径。 */
export const SUMMARY_BOUNDARY = '不含用户正文、不含绝对路径（已脱敏）、不会联网上报。';

/** 指标/操作缺失时的统一措辞（与面板一致）。 */
export const NOT_PROVIDED = '宿主未提供';

/**
 * 比较两个十进制计数字符串（`u64` 以文本传输，可能超过 JS 精确整数范围）。
 *
 * 不用 `Number`：超过 2^53 会被悄悄截断，而「把最大的那个数排错位」正好是这张表
 * 唯一的用途。也不用 `BigInt`：目标库是 ES2022，虽然支持，但这一比较只需要长度与
 * 字典序，没必要引入一个在 jsdom 里还要 polyfill 的类型。
 */
export function compareDecimalStrings(a: string, b: string): number {
  const trimA = a.replace(/^0+(?=\d)/, '');
  const trimB = b.replace(/^0+(?=\d)/, '');
  if (trimA.length !== trimB.length) {
    return trimA.length - trimB.length;
  }
  return trimA < trimB ? -1 : trimA > trimB ? 1 : 0;
}

/** 按数值降序（耗时最长的在最前）；相等时按名字升序，保证同一输入得到同一顺序。 */
export function sortCountersDesc(rows: readonly CounterRow[]): readonly CounterRow[] {
  return [...rows].sort((left, right) => {
    const byValue = compareDecimalStrings(right.value, left.value);
    if (byValue !== 0) {
      return byValue;
    }
    return left.name < right.name ? -1 : left.name > right.name ? 1 : 0;
  });
}

/**
 * 人类可读的大小，作为**附加**说明：精确字节永远同时出现。
 *
 * 只在 15 位以内做除法（2^53 安全区）：更长的值只回精确字节，宁可少一句换算，也不
 * 让一个被截断的数字看起来像证据。
 */
export function humanBytes(value: string): string | null {
  if (!/^\d+$/.test(value) || value.replace(/^0+(?=\d)/, '').length > 15) {
    return null;
  }
  const bytes = Number(value);
  if (!Number.isFinite(bytes) || bytes < 1024) {
    return null;
  }
  const units = ['KiB', 'MiB', 'GiB', 'TiB'];
  let scaled = bytes / 1024;
  let unit = 0;
  while (scaled >= 1024 && unit < units.length - 1) {
    scaled /= 1024;
    unit += 1;
  }
  return `${scaled.toFixed(1)} ${units[unit]}`;
}

/** 字节字段的展示：`52428800 字节（≈ 50.0 MiB）`，无法换算时只回精确字节。 */
export function byteFieldLabel(value: string): string {
  const human = humanBytes(value);
  return human === null ? `${value} 字节` : `${value} 字节（≈ ${human}）`;
}

/** CPU 的 `cpu_percent_milli`（千分之一百分点）。 */
export function cpuFieldLabel(value: string): string {
  if (!/^\d+$/.test(value) || value.length > 9) {
    return `${value}（千分之一百分点）`;
  }
  return `${value}（千分之一百分点，约 ${(Number(value) / 100).toFixed(2)}%）`;
}

function sampleLine(label: string, value: string | null, render: (value: string) => string): string {
  return `${label}: ${value === null ? NOT_PROVIDED : render(value)}`;
}

/**
 * 把一份 `diagnostics_report` 渲染成可粘贴的纯文本摘要。
 *
 * `at` 只用于测试注入：真实调用取当前时钟（这也是摘要里唯一一个不是宿主给的数字）。
 */
export function buildDiagnosticsSummary(report: DiagnosticsReport, at?: string): string {
  const generatedAt = at ?? new Date().toISOString();
  const operations = sortCountersDesc(report.operations);
  const lines: string[] = [
    'WorldCreation 诊断摘要（纯文本，可直接贴到 issue）',
    `生成时间(UTC): ${generatedAt}`,
    `应用版本: ${report.app_version} · 包类型: ${report.package_kind} · 平台: ${report.platform}`,
    `诊断开关: ${report.enabled ? '已开启' : '已关闭'}`,
    `schema: report ${report.schema_version} / diagnostics ${report.diagnostics_schema_version}`,
    '',
    '[本机进程采样]',
    sampleLine('RSS', report.sample.rss_bytes, byteFieldLabel),
    sampleLine('句柄数', report.sample.handle_count, (value) => value),
    sampleLine('线程数', report.sample.thread_count, (value) => value),
    sampleLine('CPU', report.sample.cpu_percent_milli, cpuFieldLabel),
    sampleLine('CPU 时间(ms)', report.sample.cpu_time_ms, (value) => value),
  ];

  if (report.sample.unavailable_reason !== null) {
    lines.push(`采样不可用原因: ${report.sample.platform}：${report.sample.unavailable_reason}`);
  }

  lines.push('', '[操作耗时（按耗时降序）]');
  if (operations.length === 0) {
    lines.push(`${NOT_PROVIDED}（宿主没有给出生命周期计数）`);
  } else {
    for (const row of operations) {
      lines.push(`${row.name} = ${row.value}`);
    }
  }

  lines.push('', '[冻结计数器]');
  if (report.metrics.length === 0) {
    lines.push(`${NOT_PROVIDED}（宿主没有给出计数器）`);
  } else {
    for (const row of report.metrics) {
      lines.push(`${row.name} = ${row.value}`);
    }
  }

  lines.push('', `[最近错误（新→旧，环内共 ${report.errors.length} 条）]`);
  if (report.errors.length === 0) {
    lines.push('（环内为空：本会话没有记录到错误）');
  } else {
    const newestFirst = [...report.errors].reverse();
    newestFirst.forEach((error, index) => {
      lines.push(`${index + 1}. ${error.code} · ${error.source} · correlation=${error.correlation_id}`);
      if (error.message.trim().length > 0) {
        lines.push(`   ${error.message}`);
      }
    });
  }

  lines.push(
    '',
    `[脱敏] 已脱敏 ${report.redaction.applied} 处` +
      (report.redaction.rules.length > 0 ? `（规则: ${report.redaction.rules.join('、')}）` : ''),
    '',
    SUMMARY_BOUNDARY,
  );

  return lines.join('\n');
}

/** 复制结果：写进剪贴板成功，或只能让用户手动复制（例如没有剪贴板权限的 webview）。 */
export type CopyOutcome = 'copied' | 'manual';

/**
 * 尽力写剪贴板，失败时回落到「手动复制」而不是假装成功。
 *
 * `navigator.clipboard` 在非安全上下文、部分 webview 或没有用户手势的调用里会缺席或
 * 抛错；这两种情况都返回 `manual`，由面板把摘要文本展开在页面上让用户自己选。
 * 绝不 `document.execCommand('copy')`：它已废弃，而且在同一批环境里同样会静默失败。
 */
export async function copyToClipboard(text: string): Promise<CopyOutcome> {
  const clipboard = typeof navigator === 'undefined' ? undefined : navigator.clipboard;
  if (clipboard === undefined || typeof clipboard.writeText !== 'function') {
    return 'manual';
  }
  try {
    await clipboard.writeText(text);
    return 'copied';
  } catch {
    return 'manual';
  }
}
