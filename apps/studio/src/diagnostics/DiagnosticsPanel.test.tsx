/**
 * Behaviour of the diagnostics panel (JOB-0030, CAP-114/115).
 *
 * The panel exists because a support conversation needs the counters, the last
 * failures and one local artifact — in text, on screen. So the assertions are
 * about what must not be smoothed over:
 *
 *   1. every number shown is the number the IPC returned. A zero renders as `0`
 *      with an explanatory line, never as a hidden table or a plausible-looking
 *      sample, and the empty state hides the tables entirely;
 *   2. the ring is reversed for reading (newest first) while the wire stays
 *      oldest-first, so a support reader sees the latest failure at the top;
 *   3. an unavailable sample shows 不可用, not a zero;
 *   4. the export button has exactly the three required states, and a new attempt
 *      clears the previous success;
 *   5. the footnote says data is local and contains no user prose.
 *
 * Every test injects a `DiagnosticsClient`; nothing mocks Tauri and nothing talks
 * to a real IPC bridge. Assertions use `textContent`/`toContain` rather than
 * jest-dom matchers, matching the rest of this suite.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import type {
  CounterRow,
  DiagnosticsClient,
  DiagnosticsExportReport,
  DiagnosticsReport,
  RecentErrorRow,
} from './client';
import { createMockDiagnosticsClient } from './client';
import { VISIBLE_ERRORS, DiagnosticsPanel } from './DiagnosticsPanel';
import { clearActionLog, recordAction } from './ActionLog';

const METRIC_NAMES = [
  'model.calls',
  'model.empty_completions',
  'model.failures',
  'projection.pages',
  'proposal.accepted',
  'proposal.expired',
  'proposal.rejected',
  'save.commits',
];

const OPERATION_NAMES = [
  'narrative.query',
  'projection.query',
  'world.export',
  'world.import',
  'world.list',
  'world.open',
];

function counters(names: readonly string[], overrides: Record<string, string> = {}): CounterRow[] {
  return names.map((name) => ({ name, value: overrides[name] ?? '0' }));
}

function report(overrides: Partial<DiagnosticsReport> = {}): DiagnosticsReport {
  return {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0',
    diagnostics_schema_version: 1,
    enabled: true,
    platform: 'windows',
    metrics: counters(METRIC_NAMES, { 'projection.pages': '12', 'model.calls': '3' }),
    operations: counters(OPERATION_NAMES, { 'projection.query': '9', 'world.open': '1' }),
    sample: {
      platform: 'windows',
      rss_bytes: '52428800',
      handle_count: '412',
      thread_count: '18',
      cpu_time_ms: '1200',
      cpu_percent_milli: '250',
      unavailable_reason: null,
    },
    errors: [],
    redaction: { applied: 0, rules: [] },
    ...overrides,
  };
}

function readyClient(value: DiagnosticsReport): DiagnosticsClient {
  return {
    async readReport() {
      return value;
    },
    async exportPackage() {
      return exportReceipt();
    },
  };
}

function exportReceipt(overrides: Partial<DiagnosticsExportReport> = {}): DiagnosticsExportReport {
  return {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0',
    directory: 'C:\\data\\diagnostics-studio-77.wcdiag',
    content_hash: 'ef'.repeat(32),
    file_count: 2,
    bytes_written: '8192',
    enabled: true,
    redactions: 4,
    correlation_id: 'studio-77',
    ...overrides,
  };
}

/** One ring row; the panel keys rows by position, so the code is enough. */
function ringRow(code: string, message: string, correlation = 'studio-1'): RecentErrorRow {
  return { code, correlation_id: correlation, source: 'projection_query', message };
}

describe('DiagnosticsPanel / ready state', () => {
  it('renders both counter tables with the API names and decimal values', async () => {
    render(<DiagnosticsPanel client={readyClient(report())} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-metrics')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-metric-projection.pages').textContent).toContain('12');
    expect(screen.getByTestId('diagnostics-metric-model.calls').textContent).toContain('3');
    // A zero is rendered as zero, not hidden.
    expect(screen.getByTestId('diagnostics-metric-save.commits').textContent).toContain('0');
    expect(screen.getByTestId('diagnostics-operation-projection.query').textContent).toContain('9');
    expect(screen.queryByTestId('diagnostics-metrics-zero')).toBeNull();
  });

  it('explains an all-zero counter block instead of hiding it', async () => {
    render(
      <DiagnosticsPanel
        client={readyClient(
          report({
            metrics: counters(METRIC_NAMES),
            operations: counters(OPERATION_NAMES),
            errors: [ringRow('INTERNAL', 'something failed')],
          }),
        )}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('diagnostics-metrics-zero')).toBeTruthy());
    expect(screen.getByTestId('diagnostics-metrics-zero').textContent).toContain('还没有走真实调用路径');
    expect(screen.getByTestId('diagnostics-operations-zero')).toBeTruthy();
  });

  it('renders the ring newest first and shows code, source and correlation id', async () => {
    const errors = [
      ringRow('INVALID_ARGUMENT', 'oldest failure', 'studio-1'),
      ringRow('PROJECTION_PAYLOAD_TOO_LARGE', 'middle failure', 'studio-2'),
      ringRow('INTERNAL', 'newest failure', 'studio-3'),
    ];
    render(<DiagnosticsPanel client={readyClient(report({ errors }))} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-errors')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-error-0-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('diagnostics-error-0-message').textContent).toContain('newest failure');
    expect(screen.getByTestId('diagnostics-error-0-correlation').textContent).toBe('studio-3');
    expect(screen.getByTestId('diagnostics-error-1-code').textContent).toBe(
      'PROJECTION_PAYLOAD_TOO_LARGE',
    );
    expect(screen.getByTestId('diagnostics-error-2-message').textContent).toContain('oldest failure');
  });

  it('caps the visible ring and says how many entries are kept', async () => {
    const errors = Array.from({ length: VISIBLE_ERRORS + 2 }, (_, index) =>
      ringRow('INTERNAL', `failure ${index}`, `studio-${index}`),
    );
    render(<DiagnosticsPanel client={readyClient(report({ errors }))} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-errors-truncated')).toBeTruthy());
    expect(screen.getByTestId('diagnostics-errors-truncated').textContent).toContain(
      `共保留 ${VISIBLE_ERRORS + 2} 条`,
    );
    expect(screen.queryByTestId(`diagnostics-error-${VISIBLE_ERRORS}`)).toBeNull();
  });

  it('renders the four samples with units and the switch state', async () => {
    render(<DiagnosticsPanel client={readyClient(report())} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-sample')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-sample-rss').textContent).toContain('52428800 字节');
    expect(screen.getByTestId('diagnostics-sample-handles').textContent).toContain('412');
    expect(screen.getByTestId('diagnostics-sample-threads').textContent).toContain('18');
    expect(screen.getByTestId('diagnostics-sample-cpu').textContent).toContain('250');
    expect(screen.getByTestId('diagnostics-enabled').textContent).toContain('已开启');
  });

  it('shows 不可用 for a sample the platform could not take', async () => {
    render(
      <DiagnosticsPanel
        client={readyClient(
          report({
            sample: {
              platform: 'linux',
              rss_bytes: null,
              handle_count: null,
              thread_count: null,
              cpu_time_ms: null,
              cpu_percent_milli: null,
              unavailable_reason: 'process sampling is implemented for Windows only',
            },
          }),
        )}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('diagnostics-sample-rss')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-sample-rss').textContent).toContain('不可用');
    expect(screen.getByTestId('diagnostics-sample-cpu').textContent).toContain('不可用');
    expect(screen.getByTestId('diagnostics-sample-reason').textContent).toContain('Windows only');
  });

  it('states that the data is local and carries no user prose', async () => {
    render(<DiagnosticsPanel client={readyClient(report())} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-footer')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-scope-note').textContent).toContain('本地采样');
    expect(screen.getByTestId('diagnostics-scope-note').textContent).toContain('不含用户正文');
    expect(screen.getByTestId('diagnostics-footer').textContent).toContain('不含用户正文');
    expect(screen.getByTestId('diagnostics-footer').textContent).toContain('不会联网上报');
  });
});

describe('DiagnosticsPanel / empty and error states', () => {
  it('shows the empty state when nothing has been counted and nothing failed', async () => {
    render(
      <DiagnosticsPanel
        client={readyClient(
          report({
            metrics: counters(METRIC_NAMES),
            operations: counters(OPERATION_NAMES),
            errors: [],
            sample: {
              platform: 'windows',
              rss_bytes: null,
              handle_count: null,
              thread_count: null,
              cpu_time_ms: null,
              cpu_percent_milli: null,
              unavailable_reason: null,
            },
          }),
        )}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('diagnostics-empty')).toBeTruthy());
    expect(screen.queryByTestId('diagnostics-metrics')).toBeNull();
    expect(screen.queryByTestId('diagnostics-export-success')).toBeNull();
  });

  it('does not treat a zero counter as empty when the ring has an entry', async () => {
    render(
      <DiagnosticsPanel
        client={readyClient(
          report({
            metrics: counters(METRIC_NAMES),
            operations: counters(OPERATION_NAMES),
            errors: [ringRow('INTERNAL', 'a failure with zero counters')],
          }),
        )}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('diagnostics-errors')).toBeTruthy());
    expect(screen.queryByTestId('diagnostics-empty')).toBeNull();
  });

  it('renders a read failure as an error card with a stable code', async () => {
    render(
      <DiagnosticsPanel
        client={createMockDiagnosticsClient({
          readFailure: { code: 'INTERNAL', message: 'sampling panicked', correlation_id: 'studio-5' },
        })}
      />,
    );

    await waitFor(() => expect(screen.getByTestId('diagnostics-error')).toBeTruthy());
    expect(screen.getByTestId('diagnostics-error-code').textContent).toBe('INTERNAL');
    expect(screen.queryByTestId('diagnostics-metrics')).toBeNull();
  });
});

describe('DiagnosticsPanel / the export button', () => {
  it('shows the in-progress state, then the path and byte count', async () => {
    let release: (receipt: DiagnosticsExportReport) => void = () => {};
    const client: DiagnosticsClient = {
      async readReport() {
        return report();
      },
      exportPackage() {
        return new Promise<DiagnosticsExportReport>((resolve) => {
          release = resolve;
        });
      },
    };
    render(<DiagnosticsPanel client={client} />);

    const button = await waitFor(() => screen.getByTestId('diagnostics-export'));
    fireEvent.click(button);

    await waitFor(() => expect(screen.getByTestId('diagnostics-export-pending')).toBeTruthy());
    expect(button.hasAttribute('disabled')).toBe(true);

    release(exportReceipt());
    await waitFor(() => expect(screen.getByTestId('diagnostics-export-success')).toBeTruthy());

    expect(screen.getByTestId('diagnostics-export-path').textContent).toContain(
      'diagnostics-studio-77.wcdiag',
    );
    expect(screen.getByTestId('diagnostics-export-bytes').textContent).toBe('8192');
    expect(screen.queryByTestId('diagnostics-export-pending')).toBeNull();
  });

  it('shows the stable code when the export is refused', async () => {
    render(
      <DiagnosticsPanel
        client={{
          async readReport() {
            return report();
          },
          async exportPackage() {
            throw {
              code: 'INVALID_ARGUMENT',
              message: 'diagnostics are disabled',
              correlation_id: 'studio-8',
              details: { reason: 'diagnostics-disabled' },
            };
          },
        }}
      />,
    );

    fireEvent.click(await waitFor(() => screen.getByTestId('diagnostics-export')));

    await waitFor(() => expect(screen.getByTestId('diagnostics-export-error')).toBeTruthy());
    expect(screen.getByTestId('diagnostics-export-error-code').textContent).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('diagnostics-export-error').textContent).toContain('诊断已关闭');
    expect(screen.queryByTestId('diagnostics-export-success')).toBeNull();
  });

  it('clears a previous success when a new attempt starts', async () => {
    let attempt = 0;
    let releaseSecond: (receipt: DiagnosticsExportReport) => void = () => {};
    const client: DiagnosticsClient = {
      async readReport() {
        return report();
      },
      exportPackage() {
        attempt += 1;
        if (attempt === 1) {
          return Promise.resolve(exportReceipt());
        }
        return new Promise<DiagnosticsExportReport>((resolve) => {
          releaseSecond = resolve;
        });
      },
    };
    render(<DiagnosticsPanel client={client} />);

    fireEvent.click(await waitFor(() => screen.getByTestId('diagnostics-export')));
    await waitFor(() => expect(screen.getByTestId('diagnostics-export-success')).toBeTruthy());

    fireEvent.click(screen.getByTestId('diagnostics-export'));
    await waitFor(() => expect(screen.getByTestId('diagnostics-export-pending')).toBeTruthy());
    expect(screen.queryByTestId('diagnostics-export-success')).toBeNull();

    releaseSecond(exportReceipt());
    await waitFor(() => expect(screen.getByTestId('diagnostics-export-success')).toBeTruthy());
  });

  it('is disabled until the report has been read', async () => {
    let release: (value: DiagnosticsReport) => void = () => {};
    const client: DiagnosticsClient = {
      readReport() {
        return new Promise<DiagnosticsReport>((resolve) => {
          release = resolve;
        });
      },
      async exportPackage() {
        return exportReceipt();
      },
    };
    render(<DiagnosticsPanel client={client} />);

    const button = screen.getByTestId('diagnostics-export');
    expect(button.hasAttribute('disabled')).toBe(true);

    release(report());
    await waitFor(() => expect(button.hasAttribute('disabled')).toBe(false));
  });

  it('re-reads the snapshot when the reload button is pressed', async () => {
    let reads = 0;
    const client: DiagnosticsClient = {
      async readReport() {
        reads += 1;
        return report({ metrics: counters(METRIC_NAMES, { 'model.calls': String(reads) }) });
      },
      async exportPackage() {
        return exportReceipt();
      },
    };
    render(<DiagnosticsPanel client={client} />);

    await waitFor(() => expect(reads).toBe(1));
    fireEvent.click(await waitFor(() => screen.getByTestId('diagnostics-reload')));

    await waitFor(() => expect(reads).toBe(2));
    await waitFor(() =>
      expect(screen.getByTestId('diagnostics-metric-model.calls').textContent).toContain('2'),
    );
  });
});
/**
 * 复制摘要与操作日志：支撑对话真正依赖的两件事。
 *
 * 摘要那条路径的价值在于「用户手上最终有什么」——所以断言的是剪贴板里那段文字本身，
 * 而不是按钮变成什么样；写不进剪贴板时必须回落成一段可选中的原文，而不是静默失败。
 *
 * 日志是模块级存储（三个面板互不相识，也没有共同父组件可以挂 Context），因此每个用例
 * 前都要清空：不然用例之间会互相污染，而这种污染只在全量跑时才出现。
 */
describe('diagnostics panel: summary copy and action log', () => {
  const original = Object.getOwnPropertyDescriptor(navigator, 'clipboard');

  beforeEach(() => {
    clearActionLog();
  });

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

  it('copies the same text the page shows, and says how long it is', async () => {
    const written: string[] = [];
    stubClipboard({
      writeText: async (text: string) => {
        written.push(text);
      },
    });

    render(<DiagnosticsPanel client={readyClient(report())} />);
    fireEvent.click(await waitFor(() => screen.getByTestId('diagnostics-copy-summary')));

    await waitFor(() =>
      expect(screen.getByTestId('diagnostics-copy-status').textContent).toContain('已复制到剪贴板'),
    );

    const copied = written[0];
    // 摘要必须自己说清来源与计数，因为复制之后它就脱离了界面上的一切解释。
    expect(copied).toContain('WorldCreation 诊断摘要');
    expect(copied).toContain('[冻结计数器]');
    expect(copied).toContain('projection.pages = 12');
    // 界面上的兜底原文与剪贴板内容同源：两处不一致会让人不知道该信哪一份。
    expect(
      screen.getByTestId('diagnostics-summary-text').textContent?.slice(0, 24),
    ).toBe(copied.slice(0, 24));
    const status = screen.getByTestId('diagnostics-copy-status').textContent ?? '';
    expect(status).toContain(String(copied.length));
  });

  it('falls back to manual copy, and keeps the text selectable, when the clipboard refuses', async () => {
    stubClipboard({
      writeText: async () => {
        throw new Error('clipboard is not allowed in this context');
      },
    });

    render(<DiagnosticsPanel client={readyClient(report())} />);
    fireEvent.click(await waitFor(() => screen.getByTestId('diagnostics-copy-summary')));

    await waitFor(() =>
      expect(screen.getByTestId('diagnostics-copy-status').textContent).toContain('请手动复制'),
    );
    // 回落不是一句道歉：那段文字必须真的在页面上、可选、可复制。
    const fallback = screen.getByTestId('diagnostics-summary-text').textContent ?? '';
    expect(fallback).toContain('WorldCreation 诊断摘要');
    expect(fallback).toContain('[脱敏]');
  });

  it('records a successful export in the action log', async () => {
    render(<DiagnosticsPanel client={readyClient(report())} />);

    await waitFor(() => expect(screen.getByTestId('diagnostics-metric-model.calls')).toBeTruthy());
    fireEvent.click(screen.getByTestId('diagnostics-export'));

    await waitFor(() => expect(screen.getByTestId('diagnostics-export-success')).toBeTruthy());
    // 导出是这个页面唯一真正「写出去」的动作，日志里必须留下它落在哪儿。
    await waitFor(() =>
      expect(screen.getByTestId('action-log-entry-0-title').textContent).toContain('导出诊断包'),
    );
    const detail = screen.getByTestId('action-log-entry-0-detail').textContent ?? '';
    expect(detail).toContain('C:\\data\\diagnostics-studio-77.wcdiag');
    expect(screen.getByTestId('action-log-count').textContent).toContain('共 1 条');
  });

  it('shows only its own scope while counting the whole session', async () => {
    // 另一个页面的动作写进同一份存储：本页的栏位不该把它显示出来，但要知道它存在。
    recordAction({ scope: 'models', title: '模型下载完成并通过 sha256 校验' });
    recordAction({ scope: 'diagnostics', title: '导出诊断包', detail: '某目录' });

    render(<DiagnosticsPanel client={readyClient(report())} />);

    await waitFor(() =>
      expect(screen.getByTestId('action-log-entry-0-title').textContent).toContain('导出诊断包'),
    );
    expect(screen.queryByTestId('action-log-entry-1')).toBeNull();
    const count = screen.getByTestId('action-log-count').textContent ?? '';
    expect(count).toContain('共 1 条');
    expect(count).toContain('会话内共 2 条');
  });

  it('starts empty and says so, rather than rendering a blank box', async () => {
    render(<DiagnosticsPanel client={readyClient(report())} />);
    await waitFor(() => expect(screen.getByTestId('action-log-empty')).toBeTruthy());
  });
});