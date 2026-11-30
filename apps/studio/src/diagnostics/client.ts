/**
 * 诊断面板的传输层（JOB-0030，CAP-114）。
 *
 * 两条命令，都以读为主：
 *
 *   - `diagnostics_report` 返回进程级计数器、最近错误环
 *     与一次进程采样的快照。它不写入任何东西。
 *   - `export_diagnostics` 要求宿主在其自身数据目录下写一个 `.wcdiag`
 *     包。目的地由宿主根据其关联 id 推导——本客户端无法指明路径，
 *     这正是让
 *     webview 无法把写入瞄准某处的原因。
 *
 * 线上形状（由本 job 的契约 §5/§6 冻结，而不是由 `@worldcreation/
 * contracts` 冻结）：计数器是 `{name, value}`，`value` 为十进制 *字符串*
 * （u64），`errors` 按环存储顺序从旧到新，每个采样
 * 字段是十进制字符串或 `null`。报告仅为其
 * schema 版本与脱敏计数使用数字。
 *
 * 这些 DTO 刻意手写于此：`packages/contracts` 由 Rust 类型生成，
 * 在本 job 的写入范围之外，因此本模块中错误的字段名
 * 必须在 `parseDiagnosticsReport` 处失败，而不是在生成类型边界处失败。
 * 这是一条声明在案的偏差（verification.md）。
 */
import { invoke } from '@tauri-apps/api/core';

/** 面板背后的纯读取（§5）。 */
export const DIAGNOSTICS_REPORT_COMMAND = 'diagnostics_report';

/** 唯一会写入任何东西的命令，且只在宿主数据目录下（§6）。 */
export const EXPORT_DIAGNOSTICS_COMMAND = 'export_diagnostics';

/** 一行计数器：稳定名与其十进制值。 */
export interface CounterRow {
  readonly name: string;
  readonly value: string;
}

/** 一次进程采样。每项测量都是可选的：采样仅限 Windows。 */
export interface ProcessSample {
  readonly platform: string;
  readonly rss_bytes: string | null;
  readonly handle_count: string | null;
  readonly thread_count: string | null;
  readonly cpu_time_ms: string | null;
  readonly cpu_percent_milli: string | null;
  /** 平台无法作答时存在；绝不是静默的零。 */
  readonly unavailable_reason: string | null;
}

/** 20 条错误环中的一行。 */
export interface RecentErrorRow {
  readonly code: string;
  readonly correlation_id: string;
  readonly source: string;
  readonly message: string;
}

/** 包过滤器移除了什么，以及哪些规则被触发。 */
export interface RedactionSummary {
  readonly applied: number;
  readonly rules: readonly string[];
}

/** `diagnostics_report`：一次读取中的计数器、环、采样、开关与版本。 */
export interface DiagnosticsReport {
  readonly schema_version: number;
  readonly package_kind: string;
  readonly app_version: string;
  readonly diagnostics_schema_version: number;
  /** 进程此刻所见的 `diagnostics.enabled` 开关。 */
  readonly enabled: boolean;
  readonly platform: string;
  readonly metrics: readonly CounterRow[];
  readonly operations: readonly CounterRow[];
  readonly sample: ProcessSample;
  /** 从旧到新，如环所存储；面板按从新到旧渲染。 */
  readonly errors: readonly RecentErrorRow[];
  readonly redaction: RedactionSummary;
}

/** `export_diagnostics`：包落在哪里以及它有多重。 */
export interface DiagnosticsExportReport {
  readonly schema_version: number;
  readonly package_kind: string;
  readonly app_version: string;
  readonly directory: string;
  readonly content_hash: string;
  readonly file_count: number;
  /** 十进制字符串：payload 加清单。 */
  readonly bytes_written: string;
  readonly enabled: boolean;
  readonly redactions: number;
  readonly correlation_id: string;
}

/** 面板所需的两次读取；一个带这两个方法的桩实现即可。 */
export interface DiagnosticsClient {
  readReport(): Promise<DiagnosticsReport>;
  exportPackage(): Promise<DiagnosticsExportReport>;
}

/** 不匹配冻结形状的 payload。抛出而非强制转换。 */
export class DiagnosticsDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'DiagnosticsDecodeError';
  }
}

/** 生产客户端：两次 `invoke`，各接一次严格解码。 */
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

/** 可以告诉 mock 客户端做的事；全都在内存中。 */
export interface MockDiagnosticsOptions {
  readonly report?: Partial<DiagnosticsReport>;
  readonly exportReport?: Partial<DiagnosticsExportReport>;
  /** `readReport` 的拒绝值；面板必须渲染它，而不是崩溃。 */
  readonly readFailure?: unknown;
  /** `exportPackage` 的拒绝值。 */
  readonly exportFailure?: unknown;
}

/**
 * 用于测试与故事的确定性内存客户端。
 *
 * 默认值刻意 *不是* 看似合理的生产数字：八个零
 * 计数器、六个零操作、一个空环，以及一个平台无法
 * 采集的采样。想要“数据存在”的测试必须自己传入它，这使
 * 编造的数字不会出现在空状态截图里。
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

/** 冻结的 §4.4 计数器名，按 API 序列化它们的顺序。 */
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

/** 冻结的生命周期计数器名（app-api `diagnostics::ops`）。 */
const DEFAULT_OPERATION_NAMES = [
  'narrative.query',
  'projection.query',
  'world.export',
  'world.import',
  'world.list',
  'world.open',
] as const;

/** 解码 `diagnostics_report` payload，拒绝其他一切。 */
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

/** 解码 `export_diagnostics` payload，拒绝其他一切。 */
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
 * 读取一个计数器块。
 *
 * 顺序与名字都是 API 的，绝不在此重排：表格必须展示
 * 进程实际计数的内容，包括这个 UI 尚不认识的名字。
 * 空块是允许的（新进程），但重复名字不允许——两行
 * 同名会让表格在基数上说谎。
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

/** 读取一个以 JSON 数字序列化的无符号计数。 */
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
 * 读取一个以十进制 *字符串* 序列化的 u64。
 *
 * 保持为字符串：`Number` 会让超过 2^53-1 的值舍入，而面板的职责
 * 是展示进程所计数的精确数字，而不是它的近似值。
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