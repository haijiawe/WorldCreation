/**
 * Transport for the narrative read path (`narrative_query`, JOB-0025).
 *
 * The side channel `narrative.sqlite` holds the *performance layer* of
 * `docs/05-domain-runtime-contracts.md` §9.6: sentences a model wrote about an
 * accepted proposal. They are not world state, they never enter `WorldState`,
 * and `state_hash` does not cover them. That is why this module's batch type is
 * deliberately separate from `ProjectionPage`: mixing the two would invite a
 * caller to treat prose as a fact.
 *
 * Wire shape (contract §3.2, frozen):
 *
 *   { world_id, tick: number | null,
 *     rows: [{ tick, sequence, proposal_id, text, text_hash, intact }],
 *     total, truncated }
 *
 * How the numbers are checked: the Rust side serialises `u64` as a JSON
 * *number* here (unlike the projection DTOs, which use decimal strings), so the
 * decoder accepts only integers in `Number.isSafeInteger` range. A world whose
 * tick or sequence exceeds 2^53-1 would be reported as a decode failure instead
 * of being silently rounded — a rounded tick would point at the wrong row.
 */
import { invoke } from '@tauri-apps/api/core';

/** The one command behind this module (host `narrative_query`, §3.1). */
export const NARRATIVE_QUERY_COMMAND = 'narrative_query';

/** Default page size the host applies when `limit` is omitted (§3.1). */
export const DEFAULT_NARRATIVE_LIMIT = 200;

/** Hard cap the host clamps any `limit` to (§3.1). */
export const MAX_NARRATIVE_LIMIT = 1_000;

/** One stored sentence, exactly as §3.2 names its fields. */
export interface NarrativeRow {
  readonly tick: number;
  readonly sequence: number;
  readonly proposal_id: string;
  readonly text: string;
  /** blake3 of `text`, 64 lowercase hex digits. */
  readonly text_hash: string;
  /**
   * The store's own verdict: does `text` still hash to `text_hash`? A `false`
   * means the row was changed outside the writer (or corrupted), not that the
   * world is inconsistent — prose is not part of the world.
   */
  readonly intact: boolean;
}

/** The §3.2 batch: rows for one tick, or for the whole world when `tick` is null. */
export interface NarrativeBatch {
  readonly world_id: string;
  /** The tick that was read, or `null` for a whole-world read. */
  readonly tick: number | null;
  readonly rows: readonly NarrativeRow[];
  /** Real row count in the range, independent of `rows.length`. */
  readonly total: number;
  /** `total > rows.length`: the caller is seeing a prefix. */
  readonly truncated: boolean;
}

/**
 * What a caller may ask for (§3.1). Every field is optional, and the omissions
 * are meaningful: no `worldId` asks for the world currently open in the host,
 * no `tick` asks for the whole world, and no `limit` asks for the host default.
 */
export interface NarrativeQueryOptions {
  readonly worldId?: string | null;
  readonly tick?: number | null;
  readonly limit?: number | null;
}

export interface NarrativeClient {
  queryNarrative(options?: NarrativeQueryOptions): Promise<NarrativeBatch>;
}

/**
 * A payload that does not match §3.2.
 *
 * Thrown instead of coercing fields: a batch with a missing `intact` flag must
 * not be rendered as "everything is fine", and a missing `total` must not
 * become `rows.length`.
 */
export class NarrativeDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'NarrativeDecodeError';
  }
}

/**
 * A request the client refused before it left the page (an empty world id, a
 * negative or non-integer tick/limit). Mirrors `ProjectionRequestError`.
 */
export class NarrativeRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'NarrativeRequestError';
  }
}

/** The invoke arguments: the frozen §3.1 snake_case parameter names. */
/**
 * The command arguments, exactly the three fields §3.1 declares.
 *
 * The index signature is not laziness: `invoke` takes `Record<string, unknown>`,
 * and a named interface without it is not assignable. Keeping the three known
 * keys typed means a typo (`worldId`, `tickk`) is still a compile error, while
 * the index signature only satisfies the transport's shape.
 */
interface NarrativeWireRequest {
  readonly [key: string]: unknown;
  world_id?: string;
  tick?: number;
  limit?: number;
}

/**
 * Builds the command arguments.
 *
 * `world_id` is left out entirely when there is none: the host declares it as
 * `Option<String>`, and an absent key is how Tauri sends `None` (the "world on
 * screen" case). Sending `world_id: ""` instead would be a different request.
 */
function buildWireRequest(options: NarrativeQueryOptions): NarrativeWireRequest {
  const worldId = options.worldId ?? null;
  if (worldId !== null && worldId.trim() === '') {
    throw new NarrativeRequestError(
      'worldId is empty: omit it to read the world on screen, or pass the id to read a specific one (contract §3.1)',
    );
  }

  const tick = options.tick ?? null;
  if (tick !== null && (!Number.isSafeInteger(tick) || tick < 0)) {
    throw new NarrativeRequestError(
      `tick ${String(tick)} is not a u64 this page can represent: it must be a non-negative safe integer (contract §3.1)`,
    );
  }

  const limit = options.limit ?? null;
  if (limit !== null && (!Number.isSafeInteger(limit) || limit < 0)) {
    throw new NarrativeRequestError(
      `limit ${String(limit)} is not a u32 this page can represent: it must be a non-negative safe integer (contract §3.1)`,
    );
  }

  // Absent, never `null`: the host deserialises three `Option<_>` fields, and
  // "absent" is how §3.1 spells "the current world" / "the whole world". Sending
  // an explicit null also deserialises to None, but a payload that never carries
  // the key cannot be misread as "explicitly empty" by any other consumer.
  return {
    ...(worldId === null ? {} : { world_id: worldId.trim() }),
    ...(tick === null ? {} : { tick }),
    ...(limit === null ? {} : { limit }),
  };
}

/** Production client: one `invoke`, then a strict decode. */
export function createTauriNarrativeClient(): NarrativeClient {
  return {
    async queryNarrative(options = {}) {
      const request = buildWireRequest(options);
      const raw = await invoke<unknown>(NARRATIVE_QUERY_COMMAND, request);
      const batch = parseNarrativeBatch(raw);
      if (request.world_id !== undefined && batch.world_id !== request.world_id) {
        throw new NarrativeDecodeError(
          `narrative.world_id is ${batch.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (request.tick !== undefined && request.tick !== null && batch.tick !== request.tick) {
        throw new NarrativeDecodeError(
          `narrative.tick is ${String(batch.tick)} but the request asked for ${request.tick}`,
        );
      }
      return batch;
    },
  };
}

/** Deterministic data for a mock client; never persisted and never world state. */
export interface MockNarrativeData {
  readonly worldId?: string;
  readonly tick?: number | null;
  readonly rows?: readonly NarrativeRow[];
  /** Overrides the derived total; use it to test a truncated view. */
  readonly total?: number;
  /** Server-side page size applied on top of the requested limit. */
  readonly pageSize?: number;
}

/**
 * Test/dev-only client over in-memory rows.
 *
 * It exists so component tests can render the three states without a desktop
 * runtime. It refuses the same requests the real client refuses, so a test
 * cannot paper over a missing world id.
 */
export function createMockNarrativeClient(data: MockNarrativeData = {}): NarrativeClient {
  const worldId = data.worldId ?? 'world-1';
  const tick = data.tick ?? null;
  const rows = data.rows ?? [];
  const pageSize = data.pageSize ?? DEFAULT_NARRATIVE_LIMIT;

  return {
    async queryNarrative(options = {}) {
      const request = buildWireRequest(options);
      // A dataset scoped to one tick answers that tick when the caller does not
      // name one; `null` means the mock store spans the whole world.
      const scope = request.tick ?? tick;
      const inScope =
        scope === null ? rows : rows.filter((row) => row.tick === scope);
      const total = data.total ?? inScope.length;
      const cap = Math.min(
        Math.max(1, request.limit ?? pageSize),
        pageSize,
      );
      const served = inScope.slice(0, cap);
      return {
        world_id: request.world_id ?? worldId,
        tick: scope,
        rows: [...served],
        total,
        truncated: total > served.length,
      };
    },
  };
}

/** Decodes the §3.2 batch, rejecting anything that is not exactly that shape. */
export function parseNarrativeBatch(value: unknown): NarrativeBatch {
  const record = requireRecord(value, 'narrative batch');
  const rowsValue = record['rows'];
  if (!Array.isArray(rowsValue)) {
    throw new NarrativeDecodeError('narrative.rows must be an array (contract §3.2)');
  }

  const rows = rowsValue.map((row, index) => parseNarrativeRow(row, `rows[${index}]`));
  const total = readU64(record, 'total', 'narrative');
  if (total < rows.length) {
    throw new NarrativeDecodeError(
      `narrative.total is ${total} but ${rows.length} rows were returned: total is the real row count, never smaller than the page (contract §3.2)`,
    );
  }

  return {
    world_id: readString(record, 'world_id', 'narrative'),
    tick: readNullableU64(record, 'tick', 'narrative'),
    rows,
    total,
    truncated: readBoolean(record, 'truncated', 'narrative'),
  };
}

function parseNarrativeRow(value: unknown, path: string): NarrativeRow {
  const record = requireRecord(value, `narrative.${path}`);
  const text = readString(record, 'text', `narrative.${path}`);
  if (text === '') {
    throw new NarrativeDecodeError(
      `narrative.${path}.text is empty: the store rejects empty prose, so an empty string here means a foreign writer`,
    );
  }
  const textHash = readString(record, 'text_hash', `narrative.${path}`);
  if (!/^[0-9a-f]{64}$/.test(textHash)) {
    throw new NarrativeDecodeError(
      `narrative.${path}.text_hash must be 64 lowercase hex digits (a blake3 digest), got ${describe(textHash)}`,
    );
  }

  return {
    tick: readU64(record, 'tick', `narrative.${path}`),
    sequence: readU64(record, 'sequence', `narrative.${path}`),
    proposal_id: readString(record, 'proposal_id', `narrative.${path}`),
    text,
    text_hash: textHash,
    intact: readBoolean(record, 'intact', `narrative.${path}`),
  };
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new NarrativeDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a string, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(
  record: Record<string, unknown>,
  key: string,
  path: string,
): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a boolean, got ${describe(value)}`,
    );
  }
  return value;
}

/**
 * Reads an unsigned 64-bit count from a JSON number.
 *
 * §3.2 serialises these as numbers, so the decoder accepts only safe integers:
 * a value beyond `Number.MAX_SAFE_INTEGER` cannot be compared or displayed
 * exactly, and guessing would be worse than saying so.
 */
function readU64(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new NarrativeDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number, contract §3.2), got ${describe(value)}`,
    );
  }
  return value;
}

function readNullableU64(
  record: Record<string, unknown>,
  key: string,
  path: string,
): number | null {
  if (record[key] === null) {
    return null;
  }
  return readU64(record, key, path);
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