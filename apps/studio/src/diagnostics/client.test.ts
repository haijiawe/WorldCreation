/**
 * The diagnostics transport's decode rules (JOB-0030).
 *
 * The panel is a support surface: a number it shows is a number support will
 * quote back, so the parsers here are strict on purpose. Counter values and
 * `bytes_written` arrive as decimal *strings* (they are u64 in Rust) and are
 * never converted to `Number`; a missing sample field is `null`, never `0`; and
 * a duplicate counter name is a decode failure, because two rows with one name
 * would misreport how many counters exist.
 *
 * These types are hand-written (packages/contracts is out of this job's scope),
 * so this file is also the place where a shape drift from app-api fails: every
 * rejection below is a case the panel must not render as data.
 */
import { describe, expect, it } from 'vitest';

import {
  DiagnosticsDecodeError,
  createMockDiagnosticsClient,
  parseDiagnosticsExportReport,
  parseDiagnosticsReport,
} from './client';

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

/** A wire-shaped report; overrides replace whole top-level keys. */
function wireReport(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0',
    diagnostics_schema_version: 1,
    enabled: true,
    platform: 'windows',
    metrics: METRIC_NAMES.map((name) => ({ name, value: '0' })),
    operations: OPERATION_NAMES.map((name) => ({ name, value: '0' })),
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

function exportReport(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0',
    directory: 'C:\\data\\diagnostics-studio-1.wcdiag',
    content_hash: 'ab'.repeat(32),
    file_count: 2,
    bytes_written: '4096',
    enabled: true,
    redactions: 3,
    correlation_id: 'studio-1',
    ...overrides,
  };
}

describe('parseDiagnosticsReport / the frozen wire shape', () => {
  it('reads both counter blocks in the order the API sent them', () => {
    const report = parseDiagnosticsReport(wireReport());

    expect(report.metrics.map((row) => row.name)).toEqual(METRIC_NAMES);
    expect(report.operations.map((row) => row.name)).toEqual(OPERATION_NAMES);
    expect(report.enabled).toBe(true);
    expect(report.platform).toBe('windows');
  });

  it('keeps a u64 counter as the exact decimal string it arrived as', () => {
    // 2^64 - 1: `Number` would round this to 18446744073709552000 and the panel
    // would then quote a number the process never counted.
    const report = parseDiagnosticsReport(
      wireReport({
        metrics: [{ name: 'model.calls', value: '18446744073709551615' }],
      }),
    );

    expect(report.metrics[0]?.value).toBe('18446744073709551615');
  });

  it('rejects a counter value that is not a decimal string', () => {
    expect(() =>
      parseDiagnosticsReport(wireReport({ metrics: [{ name: 'model.calls', value: 12 }] })),
    ).toThrowError(/must be a decimal string/);
  });

  it('rejects the same counter name listed twice', () => {
    expect(() =>
      parseDiagnosticsReport(
        wireReport({
          metrics: [
            { name: 'model.calls', value: '1' },
            { name: 'model.calls', value: '2' },
          ],
        }),
      ),
    ).toThrowError(/twice/);
  });

  it('keeps an unavailable sample as null instead of inventing a zero', () => {
    const report = parseDiagnosticsReport(
      wireReport({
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
    );

    expect(report.sample.rss_bytes).toBeNull();
    expect(report.sample.handle_count).toBeNull();
    expect(report.sample.unavailable_reason).toContain('Windows only');
  });

  it('accepts a fresh process: empty counter blocks and an empty ring', () => {
    const report = parseDiagnosticsReport(
      wireReport({ metrics: [], operations: [], errors: [] }),
    );

    expect(report.metrics).toEqual([]);
    expect(report.operations).toEqual([]);
    expect(report.errors).toEqual([]);
  });

  it('rejects a report without the switch state', () => {
    const withoutSwitch = wireReport();
    delete withoutSwitch['enabled'];

    expect(() => parseDiagnosticsReport(withoutSwitch)).toThrowError(/enabled/);
  });

  it('rejects an error ring that is not an array', () => {
    expect(() => parseDiagnosticsReport(wireReport({ errors: {} }))).toThrowError(
      /errors must be an array/,
    );
  });

  it('rejects a redaction count that is not a safe integer', () => {
    expect(() =>
      parseDiagnosticsReport(wireReport({ redaction: { applied: '3', rules: [] } })),
    ).toThrowError(/applied must be a non-negative safe integer/);
  });

  it('every rejection is a DiagnosticsDecodeError, never a TypeError', () => {
    try {
      parseDiagnosticsReport(null);
      throw new Error('the parser accepted null');
    } catch (error: unknown) {
      expect(error).toBeInstanceOf(DiagnosticsDecodeError);
    }
  });

  it('rejects a payload that is not an object at all', () => {
    expect(() => parseDiagnosticsReport('not a report')).toThrowError(/must be a JSON object/);
  });
});

describe('parseDiagnosticsExportReport / the export receipt', () => {
  it('reads the path, the byte count and the hash', () => {
    const report = parseDiagnosticsExportReport(exportReport());

    expect(report.directory).toContain('.wcdiag');
    expect(report.bytes_written).toBe('4096');
    expect(report.file_count).toBe(2);
    expect(report.redactions).toBe(3);
    expect(report.correlation_id).toBe('studio-1');
  });

  it('rejects a byte count sent as a number', () => {
    expect(() => parseDiagnosticsExportReport(exportReport({ bytes_written: 4096 }))).toThrowError(
      /bytes_written must be a decimal string/,
    );
  });

  it('rejects a content hash that is not 64 lowercase hex digits', () => {
    expect(() =>
      parseDiagnosticsExportReport(exportReport({ content_hash: 'AB'.repeat(32) })),
    ).toThrowError(/content_hash must be 64 lowercase hex digits/);
  });

  it('rejects a file count above u32', () => {
    expect(() =>
      parseDiagnosticsExportReport(exportReport({ file_count: 0x1_0000_0000 })),
    ).toThrowError(/must fit in a u32/);
  });
});

describe('createMockDiagnosticsClient / no fabricated numbers', () => {
  it('starts from zeroes, an empty ring and an unavailable sample', async () => {
    const client = createMockDiagnosticsClient();
    const report = await client.readReport();

    expect(report.metrics).toHaveLength(8);
    expect(report.metrics.every((row) => row.value === '0')).toBe(true);
    expect(report.operations).toHaveLength(6);
    expect(report.errors).toEqual([]);
    expect(report.sample.rss_bytes).toBeNull();
    expect(report.sample.unavailable_reason).not.toBeNull();
  });

  it('lets a test state what the process counted, and only that', async () => {
    const client = createMockDiagnosticsClient({
      report: { metrics: [{ name: 'projection.pages', value: '7' }] },
    });
    const report = await client.readReport();

    expect(report.metrics).toEqual([{ name: 'projection.pages', value: '7' }]);
  });

  it('throws the injected read and export failures unchanged', async () => {
    const readClient = createMockDiagnosticsClient({ readFailure: new Error('read refused') });
    await expect(readClient.readReport()).rejects.toThrowError('read refused');

    const exportClient = createMockDiagnosticsClient({ exportFailure: new Error('write refused') });
    await expect(exportClient.exportPackage()).rejects.toThrowError('write refused');
  });
});