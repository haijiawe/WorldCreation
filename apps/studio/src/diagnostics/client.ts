/**
 * Transport for the diagnostics panel (JOB-0030, CAP-114).
 *
 * Two commands, both read-mostly:
 *
 *   - `diagnostics_report` returns a snapshot of the process-wide counters, the
 *     recent-error ring and one process sample. It writes nothing.
 *   - `export_diagnostics` asks the host to write a `.wcdiag` package under its
 *     own data directory. The destination is derived by the host from its
 *     correlation id — this client cannot name a path, which is what keeps a
 *     webview from aiming the write.
 *
 * Wire shape (frozen by contract §5/§6 of the job, not by `@worldcreation/
 * contracts`): counters are `{name, value}` with `value` a decimal *string*
 * (u64), `errors` are oldest-first as the ring stores them, and every sample
 * field is a decimal string or `null`. The report uses numbers only for its
 * schema versions and the redaction count.
 *
 * The DTOs are hand-written here on purpose: `packages/contracts` is generated
 * from the Rust types and is outside this job's write scope, so a wrong field
 * name in this module must fail in `parseDiagnosticsReport` instead of at the
 * generated-type boundary. That is a declared deviation (verification.md).
 */
import { invoke } from '@tauri-apps/api/core';

/** The pure read behind the panel (§5). */
export const DIAGNOSTICS_REPORT_COMMAND = 'diagnostics_report';

/** The one command that writes anything, and only under the host's data dir (§6). */
export const EXPORT_DIAGNOSTICS_COMMAND = 'export_diagnostics';

/** One counter row: the stable name and its decimal value. */
export interface CounterRow {
  readonly name: string;
  readonly value: string;
}

/** One process sample. Every measurement is optional: sampling is Windows-only. */
export interface ProcessSample {
  readonly platform: string;
  readonly rss_bytes: string | null;
  readonly handle_count: string | null;
  readonly thread_count: string | null;
  readonly cpu_time_ms: string | null;
  readonly cpu_percent_milli: string | null;
  /** Present when the platform could not answer; never a silent zero. */
  readonly unavailable_reason: string | null;
}

/** One row of the 20-entry error ring. */
export interface RecentErrorRow {
  readonly code: string;
  readonly correlation_id: string;
  readonly source: string;
  readonly message: string;
}

/** What the package filter removed, and which rules fired. */
export interface RedactionSummary {
  readonly applied: number;
  readonly rules: readonly string[];
}

/** `diagnostics_report`: counters, ring, sample, switch and version in one read. */
export interface DiagnosticsReport {
  readonly schema_version: number;
  readonly package_kind: string;
  readonly app_version: string;
  readonly diagnostics_schema_version: number;
  /** The `diagnostics.enabled` switch as the process sees it right now. */
  readonly enabled: boolean;
  readonly platform: string;
  readonly metrics: readonly CounterRow[];
  readonly operations: readonly CounterRow[];
  readonly sample: ProcessSample;
  /** Oldest first, as the ring stores them; the panel renders newest first. */
  readonly errors: readonly RecentErrorRow[];
  readonly redaction: RedactionSummary;
}

/** `export_diagnostics`: where the package landed and what it weighs. */
export interface DiagnosticsExportReport {
  readonly schema_version: number;
  readonly package_kind: string;
  readonly app_version: string;
  readonly directory: string;
  readonly content_hash: string;
  readonly file_count: number;
  /** Decimal string: the payload plus the manifest. */
  readonly bytes_written: string;
  readonly enabled: boolean;
  readonly redactions: number;
  readonly correlation_id: string;
}

/** The two reads the panel needs; a stub with these two methods is enough. */
export interface DiagnosticsClient {
  readReport(): Promise<DiagnosticsReport>;
  exportPackage(): Promise<DiagnosticsExportReport>;
}

/** A payload that does not match the frozen shape. Thrown instead of coerced. */
export class DiagnosticsDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'DiagnosticsDecodeError';
  }
}

/** Production client: two `invoke`s, each followed by a strict decode. */
export function createTauriDiagnosticsClient(): DiagnosticsClient {
  return {
    async readReport() {
      const raw = await invoke<unknown>(DIAGNOSTICS_REPORT_COMMAND);
      return parseDiagnosticsReport(raw);
    },
    async exportPackage() {
      const raw = await invoke<unknown>(EXPORT_DIAGNOSTICS_COMMAND);
      return parseDiagnosticsExportReport(raw);
    },
  };
}

/** What a mock client may be told to do; all of it is in-memory. */
export interface MockDiagnosticsOptions {
  readonly report?: Partial<DiagnosticsReport>;
  readonly exportReport?: Partial<DiagnosticsExportReport>;
  /** Rejection value for `readReport`; the panel must render it, not crash. */
  readonly readFailure?: unknown;
  /** Rejection value for `exportPackage`. */
  readonly exportFailure?: unknown;
}

/**
 * Deterministic in-memory client for tests and stories.
 *
 * The defaults are deliberately *not* plausible production numbers: eight zero
 * counters, six zero operations, an empty ring and a sample the platform could
 * not take. A test that wants "data exists" has to pass it in, which keeps a
 * fabricated number out of an empty-state screenshot.
 */
export function createMockDiagnosticsClient(
  options: MockDiagnosticsOptions = {},
): DiagnosticsClient {
  const report: DiagnosticsReport = {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0-test',
    diagnostics_schema_version: 1,
    enabled: true,
    platform: 'test',
    metrics: [...DEFAULT_METRIC_NAMES].map((name) => ({ name, value: '0' })),
    operations: [...DEFAULT_OPERATION_NAMES].map((name) => ({ name, value: '0' })),
    sample: {
      platform: 'test',
      rss_bytes: null,
      handle_count: null,
      thread_count: null,
      cpu_time_ms: null,
      cpu_percent_milli: null,
      unavailable_reason: 'the test client does not sample a process',
    },
    errors: [],
    redaction: { applied: 0, rules: [] },
    ...options.report,
  };

  const exportReport: DiagnosticsExportReport = {
    schema_version: 1,
    package_kind: 'diagnostics',
    app_version: '0.1.0-test',
    directory: 'C:\\data\\diagnostics-studio-1.wcdiag',
    content_hash: '0'.repeat(64),
    file_count: 2,
    bytes_written: '1024',
    enabled: true,
    redactions: 0,
    correlation_id: 'studio-1',
    ...options.exportReport,
  };

  return {
    async readReport() {
      if (options.readFailure !== undefined) {
        throw options.readFailure;
      }
      return report;
    },
    async exportPackage() {
      if (options.exportFailure !== undefined) {
        throw options.exportFailure;
      }
      return exportReport;
    },
  };
}

/** The frozen §4.4 counter names, in the order the API serialises them. */
const DEFAULT_METRIC_NAMES = [
  'model.calls',
  'model.empty_completions',
  'model.failures',
  'projection.pages',
  'proposal.accepted',
  'proposal.expired',
  'proposal.rejected',
  'save.commits',
] as const;

/** The frozen lifecycle counter names (app-api `diagnostics::ops`). */
const DEFAULT_OPERATION_NAMES = [
  'narrative.query',
  'projection.query',
  'world.export',
  'world.import',
  'world.list',
  'world.open',
] as const;

/** Decodes the `diagnostics_report` payload, rejecting anything else. */
export function parseDiagnosticsReport(value: unknown): DiagnosticsReport {
  const record = requireRecord(value, 'diagnostics report');
  const sample = requireRecord(record['sample'], 'diagnostics.sample');

  return {
    schema_version: readU32(record, 'schema_version', 'diagnostics'),
    package_kind: readString(record, 'package_kind', 'diagnostics'),
    app_version: readString(record, 'app_version', 'diagnostics'),
    diagnostics_schema_version: readU32(
      record,
      'diagnostics_schema_version',
      'diagnostics',
    ),
    enabled: readBoolean(record, 'enabled', 'diagnostics'),
    platform: readString(record, 'platform', 'diagnostics'),
    metrics: readCounters(record['metrics'], 'diagnostics.metrics'),
    operations: readCounters(record['operations'], 'diagnostics.operations'),
    sample: {
      platform: readString(sample, 'platform', 'diagnostics.sample'),
      rss_bytes: readNullableString(sample, 'rss_bytes', 'diagnostics.sample'),
      handle_count: readNullableString(sample, 'handle_count', 'diagnostics.sample'),
      thread_count: readNullableString(sample, 'thread_count', 'diagnostics.sample'),
      cpu_time_ms: readNullableString(sample, 'cpu_time_ms', 'diagnostics.sample'),
      cpu_percent_milli: readNullableString(
        sample,
        'cpu_percent_milli',
        'diagnostics.sample',
      ),
      unavailable_reason: readNullableString(
        sample,
        'unavailable_reason',
        'diagnostics.sample',
      ),
    },
    errors: readErrors(record['errors']),
    redaction: parseRedaction(record['redaction']),
  };
}

/** Decodes the `export_diagnostics` payload, rejecting anything else. */
export function parseDiagnosticsExportReport(value: unknown): DiagnosticsExportReport {
  const record = requireRecord(value, 'diagnostics export report');

  return {
    schema_version: readU32(record, 'schema_version', 'diagnostics.export'),
    package_kind: readString(record, 'package_kind', 'diagnostics.export'),
    app_version: readString(record, 'app_version', 'diagnostics.export'),
    directory: readString(record, 'directory', 'diagnostics.export'),
    content_hash: readContentHash(record['content_hash']),
    file_count: readU32(record, 'file_count', 'diagnostics.export'),
    bytes_written: readDecimal(record, 'bytes_written', 'diagnostics.export'),
    enabled: readBoolean(record, 'enabled', 'diagnostics.export'),
    redactions: readU64(record, 'redactions', 'diagnostics.export'),
    correlation_id: readString(record, 'correlation_id', 'diagnostics.export'),
  };
}

function readContentHash(value: unknown): string {
  if (typeof value !== 'string' || !/^[0-9a-f]{64}$/.test(value)) {
    throw new DiagnosticsDecodeError(
      `diagnostics.export.content_hash must be 64 lowercase hex digits (a sha256 digest), got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * Reads a counter block.
 *
 * Order and names are the API's, never re-sorted here: the table must show what
 * the process actually counted, including a name this UI does not know yet. An
 * empty block is allowed (a fresh process) but a duplicate name is not — two
 * rows with one name would make the table lie about cardinality.
 */
function readCounters(value: unknown, path: string): readonly CounterRow[] {
  if (!Array.isArray(value)) {
    throw new DiagnosticsDecodeError(`${path} must be an array, got ${describe(value)}`);
  }
  const seen = new Set<string>();
  return value.map((row, index) => {
    const record = requireRecord(row, `${path}[${index}]`);
    const name = readString(record, 'name', `${path}[${index}]`);
    const counterValue = readDecimal(record, 'value', `${path}[${index}]`);
    if (seen.has(name)) {
      throw new DiagnosticsDecodeError(
        `${path} lists ${JSON.stringify(name)} twice: a counter block is a set of names`,
      );
    }
    seen.add(name);
    return { name, value: counterValue };
  });
}

function readErrors(value: unknown): readonly RecentErrorRow[] {
  if (!Array.isArray(value)) {
    throw new DiagnosticsDecodeError(
      `diagnostics.errors must be an array, got ${describe(value)}`,
    );
  }
  return value.map((row, index) => {
    const path = `diagnostics.errors[${index}]`;
    const record = requireRecord(row, path);
    return {
      code: readString(record, 'code', path),
      correlation_id: readString(record, 'correlation_id', path),
      source: readString(record, 'source', path),
      message: readString(record, 'message', path),
    };
  });
}

function parseRedaction(value: unknown): RedactionSummary {
  const record = requireRecord(value, 'diagnostics.redaction');
  const rules = record['rules'];
  if (!Array.isArray(rules) || rules.some((rule) => typeof rule !== 'string')) {
    throw new DiagnosticsDecodeError(
      `diagnostics.redaction.rules must be an array of strings, got ${describe(rules)}`,
    );
  }
  return {
    applied: readU64(record, 'applied', 'diagnostics.redaction'),
    rules: rules as readonly string[],
  };
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new DiagnosticsDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new DiagnosticsDecodeError(`${path}.${key} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (record[key] === null) {
    return null;
  }
  return readString(record, key, path);
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new DiagnosticsDecodeError(`${path}.${key} must be a boolean, got ${describe(value)}`);
  }
  return value;
}

/** Reads an unsigned count that the API serialises as a JSON number. */
function readU64(record: Record<string, unknown>, key: string, path: string): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new DiagnosticsDecodeError(
      `${path}.${key} must be a non-negative safe integer, got ${describe(value)}`,
    );
  }
  return value;
}

function readU32(record: Record<string, unknown>, key: string, path: string): number {
  const value = readU64(record, key, path);
  if (value > 0xffff_ffff) {
    throw new DiagnosticsDecodeError(`${path}.${key} must fit in a u32, got ${value}`);
  }
  return value;
}

/**
 * Reads a u64 that the API serialises as a decimal *string*.
 *
 * Kept as a string: `Number` would round a value past 2^53-1, and the panel's job
 * is to show the exact number the process counted, not an approximation of it.
 */
function readDecimal(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string' || !/^(0|[1-9][0-9]*)$/.test(value)) {
    throw new DiagnosticsDecodeError(
      `${path}.${key} must be a decimal string (u64), got ${describe(value)}`,
    );
  }
  return value;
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
  return 'an object';
}