/**
 * The transport for `growth_export` (JOB-0063): export one world's growth journal and report
 * exactly what came back.
 *
 * # Local DTOs, not generated bindings
 *
 * `GrowthExportReport` is a host-internal type: the generated
 * `packages/contracts/src/generated/bindings.ts` is built from a frozen 63-type list that
 * deliberately excludes it. This file therefore declares its own interface, exactly as
 * `apps/studio/src/transfer/WorldTransferPanel.tsx` does for `WorldCardReport`. The generated file
 * is not edited or regenerated.
 *
 * # snake_case on the wire
 *
 * The host command is `#[tauri::command(rename_all = "snake_case")]`, so the argument is
 * `world_id`, not `worldId`. A camelCase key does not fail loudly: it arrives as a missing
 * argument and the host answers `INVALID_ARGUMENT`. Every request object here is frozen and named
 * after the wire spelling for that reason.
 *
 * # Why the arithmetic is checked here
 *
 * `crates/app-api/src/growth.rs:211-232` guarantees
 * `records_written + skipped.subject_is_not_a_being + skipped.other_kind === narrative_rows`: every
 * narrative row either becomes a journal line or lands in one skip bucket. The panel is going to
 * print those four numbers next to each other, so if they ever stop adding up the honest thing to
 * do is refuse the report, not to render a set of counts that quietly contradicts itself. The same
 * reasoning covers `narrative-store-missing`: that reason is only produced when the store file was
 * absent, which means zero rows, which means all three counts are zero. A report claiming
 * "no narrative database" while also reporting written records is not a report to display.
 */
import { invoke } from '@tauri-apps/api/core';

import { NARRATIVE_QUERY_COMMAND, parseNarrativeBatch, type NarrativeBatch } from '../narrative/client';

import { SAMPLE_PAGE_LIMIT } from './samples';

/** The registered command name; a test in `apps/studio/src-tauri/src/lib.rs` pins the set. */
export const GROWTH_EXPORT_COMMAND = 'growth_export';

/** The only `reason` the host uses for a normal, non-error answer. */
export const REASON_NARRATIVE_STORE_MISSING = 'narrative-store-missing';

/** The `details.reason` on the one write failure the export has. */
export const REASON_GROWTH_DIR_UNWRITABLE = 'growth-dir-unwritable';

/** Per-bucket skip counts, in the host's own field names. */
export interface GrowthSkipped {
  /** Rows whose subject is not a being (a creature, or an id the world no longer has). */
  readonly subject_is_not_a_being: number;
  /** Rows skipped for any other reason. Reserved by the host; currently always zero. */
  readonly other_kind: number;
}

/**
 * What `growth_export` answered.
 *
 * Field names are the wire names: `journal_path` is a real path the host wrote, and the panel
 * prints it verbatim because a user may need to open it.
 */
export interface GrowthExportReport {
  readonly world_id: string;
  readonly world_name: string;
  readonly journal_path: string;
  readonly names_path: string;
  readonly records_written: number;
  readonly narrative_rows: number;
  readonly skipped: GrowthSkipped;
  /** `narrative-store-missing` when the world never narrated; otherwise null. */
  readonly reason: string | null;
}

/** The dependency-injection seam: tests pass a stub, the app passes the Tauri client. */
export interface GrowthClient {
  /**
   * Export the journal for `worldId`.
   *
   * `worldId === null` lets the host resolve the focused world itself; the panel always passes a
   * concrete id because it only exists inside a selected world.
   */
  export(worldId: string | null): Promise<GrowthExportReport>;
  /**
   * 可选：读一页叙事行，给「样本流」当数据来源。
   *
   * 为什么是可选方法：宿主**没有**“按样本读成长档案”的命令（命令表只有 `growth_export`，
   * `apps/studio/src-tauri/src/lib.rs:203`），所以这一页只能用已注册的 `narrative_query`
   * （`lib.rs:181`）去读同一份叙事库。做成可选而不是必需，是为了不逼着每个注入的 client
   * （包括既有的测试 stub 与 `WorldPage` 的默认 client）都实现它——没有这个方法时面板显示
   * “这个宿主不提供逐样本读取”，而不是假装有。
   */
  readonly readSamples?: (worldId: string | null, limit?: number) => Promise<NarrativeBatch>;
}

/** A decoded value did not satisfy the host's own contract. Never a user error. */
export class GrowthDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'GrowthDecodeError';
  }
}

/** The request could not be built, so nothing was sent. Never a host answer. */
export class GrowthRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'GrowthRequestError';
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
  if (typeof value === 'number' || typeof value === 'boolean') {
    return String(value);
  }
  if (Array.isArray(value)) {
    return 'an array';
  }
  return typeof value;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new GrowthDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, what: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new GrowthDecodeError(`${what}.${field} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  field: string,
  what: string,
): string | null {
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new GrowthDecodeError(
      `${what}.${field} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

/** A u64 count: a non-negative safe integer. Floats and negatives are contract violations. */
function readCount(record: Record<string, unknown>, field: string, what: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new GrowthDecodeError(
      `${what}.${field} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * Decode one `GrowthExportReport`, checking the invariants the host guarantees.
 *
 * This is deliberately strict. The panel's entire job is to tell the user what happened, so a
 * report whose numbers cannot all be true at once must not become text on a screen.
 */
export function parseGrowthReport(value: unknown): GrowthExportReport {
  const what = 'growth_export';
  const record = requireRecord(value, what);

  const skipped = requireRecord(record['skipped'], `${what}.skipped`);
  const report: GrowthExportReport = {
    world_id: readString(record, 'world_id', what),
    world_name: readString(record, 'world_name', what),
    journal_path: readString(record, 'journal_path', what),
    names_path: readString(record, 'names_path', what),
    records_written: readCount(record, 'records_written', what),
    narrative_rows: readCount(record, 'narrative_rows', what),
    skipped: {
      subject_is_not_a_being: readCount(
        skipped,
        'subject_is_not_a_being',
        `${what}.skipped`,
      ),
      other_kind: readCount(skipped, 'other_kind', `${what}.skipped`),
    },
    reason: readNullableString(record, 'reason', what),
  };

  // Every narrative row is either written or skipped into exactly one bucket. If this does not
  // hold the count line would contradict itself, which is worse than an error card.
  const accounted =
    report.records_written +
    report.skipped.subject_is_not_a_being +
    report.skipped.other_kind;
  if (accounted !== report.narrative_rows) {
    throw new GrowthDecodeError(
      `${what} is internally inconsistent: records_written (${report.records_written}) + ` +
        `skipped.subject_is_not_a_being (${report.skipped.subject_is_not_a_being}) + ` +
        `skipped.other_kind (${report.skipped.other_kind}) = ${accounted}, but ` +
        `narrative_rows is ${report.narrative_rows}`,
    );
  }

  // `narrative-store-missing` is produced only when the side-channel file was absent, so it can
  // only ever come with zero rows and zero writes. A report that says "no database" and also
  // "wrote 40 records" is the exact confusion this panel exists to prevent.
  if (report.reason === REASON_NARRATIVE_STORE_MISSING && report.narrative_rows !== 0) {
    throw new GrowthDecodeError(
      `${what} says reason = ${REASON_NARRATIVE_STORE_MISSING} but reports ` +
        `${report.narrative_rows} narrative rows; a missing store has no rows to read`,
    );
  }

  return report;
}

/**
 * The production client: one `invoke`, then a strict decode.
 *
 * `world_id` is omitted rather than sent as null when there is no world, matching the host's
 * `Option<String>`: a present-but-empty string would read as a real id.
 */
export function createTauriGrowthClient(): GrowthClient {
  return {
    async export(worldId) {
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new GrowthRequestError(
            `growth_export needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      const raw = await invoke<unknown>(GROWTH_EXPORT_COMMAND, request);
      const report = parseGrowthReport(raw);
      // Echo check: the host must export the world that was asked for, or the paths printed
      // below belong to a different world than the one on screen.
      if (worldId !== null && report.world_id !== worldId) {
        throw new GrowthDecodeError(
          `growth_export answered for world ${JSON.stringify(report.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return report;
    },
    async readSamples(worldId, limit = SAMPLE_PAGE_LIMIT) {
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new GrowthRequestError(
            `readSamples needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      if (!Number.isSafeInteger(limit) || limit < 0) {
        throw new GrowthRequestError(
          `readSamples needs a non-negative integer limit, got ${describe(limit)}`,
        );
      }
      request['limit'] = limit;

      const raw = await invoke<unknown>(NARRATIVE_QUERY_COMMAND, request);
      const batch = parseNarrativeBatch(raw);
      // 回声检查：读回来的必须是被要求的世界，否则这一页样本属于另一个世界。
      if (worldId !== null && batch.world_id !== worldId) {
        throw new GrowthDecodeError(
          `narrative_query answered for world ${JSON.stringify(batch.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return batch;
    },
  };
}

/** What a test can inject. Deliberately narrow: no behaviour a test does not ask for. */
export interface StubGrowthData {
  /** The report(s) to answer with, in call order. The last one repeats. */
  readonly reports?: readonly GrowthExportReport[];
  /** A value to throw instead of answering. */
  readonly error?: unknown;
  /**
   * 样本流要读的叙事批次，按调用顺序，最后一个重复。
   *
   * 只有给了 `samples` 或 `sampleError` 时，stub 才带 `readSamples`——这样“宿主不提供逐样本读取”
   * 这条分支也能被测试到，而不是被一个永远存在的方法掩盖。
   */
  readonly samples?: readonly NarrativeBatch[];
  /** `readSamples` 抛出的值。 */
  readonly sampleError?: unknown;
}

/**
 * A stub client that behaves like the real one: it validates through the same parser and throws
 * rather than inventing a report.
 */
export function createStubGrowthClient(data: StubGrowthData): GrowthClient & {
  readonly calls: readonly (string | null)[];
  readonly sampleCalls: readonly (string | null)[];
} {
  const reports = data.reports ?? [];
  const samples = data.samples ?? [];
  const calls: (string | null)[] = [];
  const sampleCalls: (string | null)[] = [];

  const client: GrowthClient & {
    readonly calls: readonly (string | null)[];
    readonly sampleCalls: readonly (string | null)[];
  } = {
    calls,
    sampleCalls,
    async export(worldId) {
      calls.push(worldId);
      if (data.error !== undefined) {
        throw data.error;
      }
      if (reports.length === 0) {
        throw new GrowthRequestError(
          'createStubGrowthClient: export needs at least one report (or an error) in its data',
        );
      }
      const index = Math.min(calls.length - 1, reports.length - 1);
      const chosen = reports[index];
      if (chosen === undefined) {
        throw new GrowthRequestError('createStubGrowthClient: no report for this call');
      }
      // Round-trip through the parser so a fixture that could not come off the wire fails in the
      // test rather than passing a report the real client would have refused.
      return parseGrowthReport(chosen);
    },
    // 只有数据里明确给了样本（或样本错误）才提供这个方法：可选能力必须能被“没有”测到。
    // 用条件展开而不是事后赋值，是因为 `GrowthClient.readSamples` 是 readonly 属性。
    ...(data.samples === undefined && data.sampleError === undefined
      ? {}
      : {
          async readSamples(worldId: string | null) {
            sampleCalls.push(worldId);
            if (data.sampleError !== undefined) {
              throw data.sampleError;
            }
            if (samples.length === 0) {
              throw new GrowthRequestError(
                'createStubGrowthClient: readSamples needs at least one batch (or a sampleError) in its data',
              );
            }
            const index = Math.min(sampleCalls.length - 1, samples.length - 1);
            const chosen = samples[index];
            if (chosen === undefined) {
              throw new GrowthRequestError('createStubGrowthClient: no sample batch for this call');
            }
            // 同样往返一次解析器：fixture 若不能真的过关，这里就该失败。
            return parseNarrativeBatch(chosen);
          },
        }),
  };

  return client;
}
