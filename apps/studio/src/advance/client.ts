/**
 * The transport for `advance_world` (JOB-0064): run ticks on one world and report where it now
 * stands.
 *
 * # Local DTOs, not generated bindings
 *
 * `AdvanceReport` is a host-internal type: the generated
 * `packages/contracts/src/generated/bindings.ts` is built from a frozen 63-type list that
 * deliberately excludes it, the same way it excludes `GrowthExportReport`. This file declares its
 * own interface instead of editing or regenerating the generated file.
 *
 * # snake_case on the wire
 *
 * The host command is `#[tauri::command(rename_all = "snake_case")]`, so the argument names are
 * `world_id` and `ticks`. A camelCase key does not fail loudly — it arrives as a missing argument
 * and the host answers `INVALID_ARGUMENT` — so the request object below is named after the wire
 * spelling.
 *
 * # Why the report is checked rather than trusted
 *
 * This is the only command that *writes*, and its report is the only evidence the UI has that
 * anything moved. Three claims have to hold for a report to be displayable:
 *
 *   * `to_tick >= from_tick`, and the difference is at most `ADVANCE_MAX_TICKS` — the command
 *     cannot have run more ticks than it accepts;
 *   * both ticks and the hash are well formed (decimal `u64`, 32-digit / 64-digit lowercase hex) —
 *     a malformed id or hash would be rendered as text that no other command produced;
 *   * the ticks are safe integers — a `u64` above 2^53 arriving through `JSON.parse` has already
 *     lost precision, and a tick that quietly changed value is worse than a refusal.
 *
 * A report that fails any of these becomes an `AdvanceDecodeError`, which is a contract bug, not a
 * user condition. The panel says so instead of drawing a plausible-looking tick.
 */
import { invoke } from '@tauri-apps/api/core';

/** The registered command name; a test in `apps/studio/src-tauri/src/lib.rs` pins the set. */
export const ADVANCE_WORLD_COMMAND = 'advance_world';

/**
 * The most ticks one call accepts, mirroring `app_api::advance::ADVANCE_MAX_TICKS`.
 *
 * Duplicated on purpose: the panel offers the same steps the host accepts, and a UI that offered
 * a step the host refuses would produce a failure the user could have avoided.
 */
export const ADVANCE_MAX_TICKS = 1000;

/** The `details.reason` the host attaches when the request asked for more than the cap. */
export const REASON_ADVANCE_TOO_MANY_TICKS = 'advance_too_many_ticks';

/** The `details.reason` the host attaches when the request asked for zero ticks. */
export const REASON_ADVANCE_NOTHING_TO_DO = 'advance_zero_ticks';

/**
 * What `advance_world` answered.
 *
 * Field names are the wire names. Both ticks are decimal strings for the same reason
 * `WorldOverviewRow.tick` is: a `u64` above 2^53 does not survive `JSON.parse` as a number.
 */
export interface AdvanceReport {
  /** The world that moved, 32-digit lowercase hex. */
  readonly world_id: string;
  /** The tick the world stood at before this call, as a decimal string. */
  readonly from_tick: string;
  /** The tick it stands at now, as a decimal string. */
  readonly to_tick: string;
  /** Events appended by the ticks this call ran. */
  readonly events: number;
  /** Wall-clock milliseconds this call spent moving the clock, including its one save. */
  readonly elapsed_ms: number;
  /** The world's state hash after the advance, 64 lowercase hex digits. */
  readonly state_hash: string;
}

/** The dependency-injection seam: tests pass a stub, the app passes the Tauri client. */
export interface AdvanceClient {
  /**
   * Run `ticks` ticks on `worldId`.
   *
   * `worldId === null` lets the host advance the world on screen; the panel always passes a
   * concrete id because it only exists inside a selected world.
   */
  advance(worldId: string | null, ticks: number): Promise<AdvanceReport>;
}

/** A decoded value did not satisfy the host's own contract. Never a user error. */
export class AdvanceDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AdvanceDecodeError';
  }
}

/** The request could not be built, so nothing was sent. Never a host answer. */
export class AdvanceRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AdvanceRequestError';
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
    throw new AdvanceDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, field: string, what: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new AdvanceDecodeError(`${what}.${field} must be a string, got ${describe(value)}`);
  }
  return value;
}

/** A non-negative safe integer (a `u64` count or elapsed time that survived JSON). */
function readCount(record: Record<string, unknown>, field: string, what: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * A `u64` rendered as a decimal string, returned as the number it denotes.
 *
 * The string is the wire form; the number is what the panel compares and prints. A value that
 * cannot be held exactly is refused rather than rounded.
 */
function readTick(record: Record<string, unknown>, field: string, what: string): number {
  const text = readString(record, field, what);
  if (!/^(0|[1-9][0-9]*)$/.test(text)) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be a decimal u64 string without sign or padding, got ` +
        JSON.stringify(text),
    );
  }
  const value = Number(text);
  if (!Number.isSafeInteger(value)) {
    throw new AdvanceDecodeError(
      `${what}.${field} is ${JSON.stringify(text)}, which is not exactly representable as a ` +
        'JavaScript number; refusing to report a rounded tick',
    );
  }
  return value;
}

/** Lowercase hex of exactly `length` digits. */
function readHex(value: string, field: string, what: string, length: number): string {
  if (value.length !== length || !/^[0-9a-f]+$/.test(value)) {
    throw new AdvanceDecodeError(
      `${what}.${field} must be ${length} lowercase hex digits, got ${JSON.stringify(value)}`,
    );
  }
  return value;
}

/**
 * Decode one `AdvanceReport`, checking the invariants the host guarantees.
 *
 * Strict on purpose: the numbers on screen are the only record a user has of a write that already
 * happened on disk.
 */
export function parseAdvanceReport(value: unknown): AdvanceReport {
  const what = ADVANCE_WORLD_COMMAND;
  const record = requireRecord(value, what);

  const worldId = readHex(readString(record, 'world_id', what), 'world_id', what, 32);
  const fromTick = readTick(record, 'from_tick', what);
  const toTick = readTick(record, 'to_tick', what);
  const stateHash = readHex(readString(record, 'state_hash', what), 'state_hash', what, 64);

  if (toTick < fromTick) {
    throw new AdvanceDecodeError(
      `${what} reports to_tick (${toTick}) below from_tick (${fromTick}); a clock that runs ` +
        'backwards is not a report to display',
    );
  }
  const ran = toTick - fromTick;
  if (ran > ADVANCE_MAX_TICKS) {
    throw new AdvanceDecodeError(
      `${what} reports ${ran} ticks ran, but one call accepts at most ${ADVANCE_MAX_TICKS}`,
    );
  }

  return {
    world_id: worldId,
    from_tick: String(fromTick),
    to_tick: String(toTick),
    events: readCount(record, 'events', what),
    elapsed_ms: readCount(record, 'elapsed_ms', what),
    state_hash: stateHash,
  };
}

/**
 * How many ticks a report says actually ran.
 *
 * Equal to the requested count unless the host's deadline stopped the loop early, which is the
 * one case where the panel must not say "done" without qualification.
 */
export function ticksRun(report: AdvanceReport): number {
  return Number(report.to_tick) - Number(report.from_tick);
}

/**
 * The production client: one `invoke`, then a strict decode.
 *
 * `world_id` is omitted rather than sent as null when there is no world, matching the host's
 * `Option<String>`: a present-but-empty string would read as a real id.
 */
export function createTauriAdvanceClient(): AdvanceClient {
  return {
    async advance(worldId, ticks) {
      if (!Number.isSafeInteger(ticks) || ticks < 1 || ticks > ADVANCE_MAX_TICKS) {
        throw new AdvanceRequestError(
          `advance_world needs a whole tick count in 1..=${ADVANCE_MAX_TICKS}, got ` +
            describe(ticks),
        );
      }
      const request: Record<string, unknown> = {};
      if (worldId !== null) {
        if (typeof worldId !== 'string' || worldId.trim() === '') {
          throw new AdvanceRequestError(
            `advance_world needs a non-blank world id or null, got ${describe(worldId)}`,
          );
        }
        request['world_id'] = worldId;
      }
      request['ticks'] = ticks;

      const raw = await invoke<unknown>(ADVANCE_WORLD_COMMAND, request);
      const report = parseAdvanceReport(raw);
      // Echo check: the host must have advanced the world that was asked for, or the tick printed
      // below belongs to a different world than the one on screen.
      if (worldId !== null && report.world_id !== worldId) {
        throw new AdvanceDecodeError(
          `advance_world answered for world ${JSON.stringify(report.world_id)} but ` +
            `${JSON.stringify(worldId)} was requested`,
        );
      }
      return report;
    },
  };
}

/** What a test can inject. Deliberately narrow: no behaviour a test does not ask for. */
export interface StubAdvanceData {
  /** The report(s) to answer with, in call order. The last one repeats. */
  readonly reports?: readonly AdvanceReport[];
  /** A value to throw instead of answering. */
  readonly error?: unknown;
}

/** One recorded call to a stub client. */
export interface AdvanceCall {
  readonly worldId: string | null;
  readonly ticks: number;
}

/**
 * A stub client that behaves like the real one: it validates through the same parser and throws
 * rather than inventing a report.
 */
export function createStubAdvanceClient(data: StubAdvanceData): AdvanceClient & {
  readonly calls: readonly AdvanceCall[];
} {
  const reports = data.reports ?? [];
  const calls: AdvanceCall[] = [];

  return {
    calls,
    async advance(worldId, ticks) {
      calls.push({ worldId, ticks });
      if (data.error !== undefined) {
        throw data.error;
      }
      if (reports.length === 0) {
        throw new AdvanceRequestError(
          'createStubAdvanceClient: advance needs at least one report (or an error) in its data',
        );
      }
      const index = Math.min(calls.length - 1, reports.length - 1);
      const chosen = reports[index];
      if (chosen === undefined) {
        throw new AdvanceRequestError('createStubAdvanceClient: no report for this call');
      }
      // Round-trip through the parser so a fixture that could not come off the wire fails in the
      // test rather than passing a report the real client would have refused.
      return parseAdvanceReport(chosen);
    },
  };
}
