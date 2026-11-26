/**
 * The single transport seam for the §4.3 star map.
 *
 * `invoke` is called in exactly one place in the app for this view (here), so the
 * page and its hook never touch Tauri and a test can inject a stub instead of
 * mocking the bridge — the same rule `projection/client.ts` follows for the world
 * page.
 *
 * Wire command and argument shape (JOB-0006 §4.3.1):
 *
 *   invoke('universe_map', { universe_seed, cursor, limit })
 *     -> UniverseMapPage
 *
 * DECISION — the request is validated here as well as in `app-api`.
 * §4.3 makes a bad seed/cursor/limit an `INVALID_ARGUMENT`; that rule is a
 * property of the *request*, so the client refuses it before the round trip and
 * reports it through the same typed error the backend would produce. The
 * backend check stays authoritative (a hand-rolled caller can still reach it);
 * this one only turns a class of user-visible failures into an instant, offline
 * message. Both halves are pinned by tests (`client.test.ts` here, and
 * `crates/app-api/tests/universe_map.rs` there).
 *
 * DECISION — `limit` is never silently clamped.
 * §4.3 forbids truncating an out-of-range `limit`; the maximum (64) is exported
 * so the page can disable "加载更多" instead of asking for a page it will not get.
 *
 * Decoding rules this file enforces (each pinned by `client.test.ts`):
 *
 * - `universe_seed` and `world_seed` must arrive as decimal STRINGS; a JSON
 *   number is rejected rather than coerced, because a u64 above 2^53 has already
 *   lost precision by then.
 * - `mean_temperature_milli_c` must be an INTEGER number and is kept verbatim.
 *   It is `Fixed`'s Q20 raw value, not degrees: the client never divides it, so
 *   no precision is lost before the page decides how to render it.
 * - `next_cursor` must be PRESENT and `string | null` (a plain `Option` without
 *   `skip_serializing_if`); a non-null cursor must match `s<positive decimal>`.
 * - `lod`, `kind` and `spectral_class` must stay inside the frozen sets.
 * - Systems arrive in strictly ascending, contiguous `system_index`, planets in
 *   ascending `orbit_index` (§4.3.1): a page that skips or repeats a system is a
 *   contract violation, not something to sort away silently.
 * - A page must echo the seed that was requested; a mismatch would show one
 *   universe under another seed's heading.
 * - Nothing here reads or expects `detail` (§4.3.2): the type has no such field.
 */
import { invoke } from '@tauri-apps/api/core';

import {
  PLANET_KINDS,
  PLANET_LODS,
  SPECTRAL_CLASSES,
  type PlanetRow,
  type StarRow,
  type StarSystemRow,
  type UniverseMapPage,
  type UniverseTotals,
} from './types';

/** The star-map command the page uses. */
export const UNIVERSE_MAP_COMMAND = 'universe_map';

/** §4.3.1: `limit` defaults to 16 systems when the caller sends `null`. */
export const UNIVERSE_MAP_DEFAULT_LIMIT = 16;

/** §4.3.1: `limit` above this is `INVALID_ARGUMENT`, never a silent clamp. */
export const UNIVERSE_MAP_MAX_LIMIT = 64;

/** Caller-facing options for one star-map page. */
export interface UniverseMapOptions {
  /** Decimal u64 as text; the client refuses `"0"`, blanks and non-decimals. */
  readonly universeSeed: string;
  /** `null`/omitted asks for the first page; otherwise a previous `next_cursor` verbatim. */
  readonly cursor?: string | null;
  /** Requested number of systems; omitted sends `null` and the backend applies 16. */
  readonly limit?: number | null;
}

/** Read-only star-map client. One method: the view is not parameterised. */
export interface UniverseMapClient {
  loadUniverseMap(options: UniverseMapOptions): Promise<UniverseMapPage>;
}

/**
 * A star-map page did not match the frozen §4.3 DTO.
 *
 * Distinct from a transport `ApiError`: retrying cannot fix a schema mismatch, so
 * `universe/errors.ts` renders it as a not-retryable contract failure.
 */
export class UniverseDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'UniverseDecodeError';
  }
}

/**
 * A request this client refused to send.
 *
 * Mirrors `app-api`'s `INVALID_ARGUMENT` for the star map: the same three inputs
 * (seed, cursor, limit) are checked, so the user sees one class of message
 * whether the defect was caught offline or on the other side of IPC.
 */
export class UniverseRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'UniverseRequestError';
  }
}

/**
 * §4.3.1: the seed is a decimal u64, and `"0"` names no universe.
 *
 * Rejecting here means a typo is answered instantly; the same input also reaches
 * `app-api` as `INVALID_ARGUMENT` if a different caller sends it.
 */
export function requireUniverseSeed(seed: string, what = 'universe_seed'): string {
  if (typeof seed !== 'string' || !/^[1-9]\d*$/.test(seed)) {
    throw new UniverseRequestError(
      `${what} must be a decimal u64 without leading zeros, blanks or a sign (got ${JSON.stringify(
        String(seed),
      )}); "0" names no universe (contract §4.3.1)`,
    );
  }
  return seed;
}

/** §4.3.1: cursors are minted by the backend as `s<positive decimal>`. */
export function requireUniverseCursor(cursor: string | null): string | null {
  if (cursor === null) {
    return null;
  }
  if (typeof cursor !== 'string' || !/^s[1-9]\d*$/.test(cursor)) {
    throw new UniverseRequestError(
      `cursor must be a next_cursor minted by a previous page ("s<system_index>", got ${JSON.stringify(
        String(cursor),
      )}) (contract §4.3.1)`,
    );
  }
  return cursor;
}

/** §4.3.1: `limit` is 1..=64 inclusive; out of range is refused, never clamped. */
export function requireUniverseLimit(limit: number | null): number | null {
  if (limit === null) {
    return null;
  }
  if (!Number.isInteger(limit) || limit < 1 || limit > UNIVERSE_MAP_MAX_LIMIT) {
    throw new UniverseRequestError(
      `limit must be an integer in 1..=${UNIVERSE_MAP_MAX_LIMIT}, got ${String(
        limit,
      )} (contract §4.3.1)`,
    );
  }
  return limit;
}

/**
 * Builds the wire request from the caller's options.
 *
 * The shape is `UniverseMapRequest` spelled out field by field, so when these DTOs
 * move into `@worldcreation/contracts` (see `types.ts`) this becomes a compile
 * error instead of a silently different payload.
 */
function buildWireRequest(options: UniverseMapOptions) {
  return {
    universe_seed: requireUniverseSeed(options.universeSeed),
    cursor: requireUniverseCursor(options.cursor ?? null),
    limit: requireUniverseLimit(options.limit ?? null),
  };
}

/** Production client: one thin `invoke`, decoded and type-guarded. */
export function createTauriUniverseClient(): UniverseMapClient {
  return {
    async loadUniverseMap(options) {
      const request = buildWireRequest(options);
      const raw = await invoke<unknown>(UNIVERSE_MAP_COMMAND, request);
      const page = parseUniverseMapPage(raw);

      // A page must belong to the seed that was asked for: otherwise a stale or
      // mixed-up response would render another universe under this heading.
      if (page.universe_seed !== request.universe_seed) {
        throw new UniverseDecodeError(
          `universe_map.universe_seed is ${page.universe_seed} but the request asked for ${request.universe_seed}`,
        );
      }
      return page;
    },
  };
}

/** The universe the mock client serves; totals are derived, never passed in. */
export interface MockUniverseData {
  readonly universeSeed: string;
  readonly generatorVersion?: number;
  readonly datasetVersion?: number;
  readonly systems: readonly StarSystemRow[];
  /** Planets the mock pretends were dropped to fit the budget; default 0. */
  readonly truncatedPlanets?: number;
  /** Cap the mock applies on top of the requested limit; default is the real 64. */
  readonly maxLimit?: number;
}

/**
 * Deterministic in-memory star map for component tests.
 *
 * It pages exactly like `app-api` does — `limit` systems per page, cursor
 * `s<next system_index>`, `null` on the last page even when it is exactly full —
 * so the page's "load more" path is exercised without IPC.
 */
export function createMockUniverseMapClient(data: MockUniverseData): UniverseMapClient {
  const totals = totalsOf(data.systems);

  return {
    async loadUniverseMap(options) {
      const seed = requireUniverseSeed(options.universeSeed);
      const limit = requireUniverseLimit(options.limit ?? null) ?? UNIVERSE_MAP_DEFAULT_LIMIT;
      const cursor = requireUniverseCursor(options.cursor ?? null);
      const cap = data.maxLimit ?? UNIVERSE_MAP_MAX_LIMIT;
      const pageSize = Math.min(limit, cap);

      if (seed !== data.universeSeed) {
        throw new UniverseDecodeError(
          `the mock universe has seed ${data.universeSeed}, not ${seed}`,
        );
      }

      const start = cursor === null ? 0 : Number(cursor.slice(1));
      if (start > data.systems.length) {
        throw new UniverseRequestError(
          `cursor ${cursor} points past the ${data.systems.length} systems of this universe`,
        );
      }

      const end = Math.min(start + pageSize, data.systems.length);
      return {
        universe_seed: data.universeSeed,
        generator_version: data.generatorVersion ?? 1,
        dataset_version: data.datasetVersion ?? 1,
        totals,
        systems: data.systems.slice(start, end).map(cloneSystem),
        next_cursor: end < data.systems.length ? `s${end}` : null,
        truncated_planets: data.truncatedPlanets ?? 0,
      };
    },
  };
}

function totalsOf(systems: readonly StarSystemRow[]): UniverseTotals {
  const totals: UniverseTotals = { systems: systems.length, ...{ planets: 0, full: 0, reduced: 0, aggregate: 0 } };
  const mutable = { ...totals };
  for (const system of systems) {
    for (const planet of system.planets) {
      mutable.planets += 1;
      if (planet.lod === 'full') {
        mutable.full += 1;
      } else if (planet.lod === 'reduced') {
        mutable.reduced += 1;
      } else {
        mutable.aggregate += 1;
      }
    }
  }
  return mutable;
}

function cloneSystem(system: StarSystemRow): StarSystemRow {
  return {
    system_index: system.system_index,
    world_seed: system.world_seed,
    star: { ...system.star },
    planets: system.planets.map((planet) => ({ ...planet })),
  };
}

/**
 * Decodes one `universe_map` payload against §4.3.1.
 *
 * Exported because the strictness is the point: tests decode hand-built payloads
 * that are wrong in exactly one way each, and the page's client never has to
 * guess which rule failed.
 */
export function parseUniverseMapPage(value: unknown): UniverseMapPage {
  const page = requireRecord(value, 'universe_map page');

  const universeSeed = readDecimalText(page, 'universe_seed', 'universe_map');
  const generatorVersion = readCount(page, 'generator_version', 'universe_map');
  const datasetVersion = readCount(page, 'dataset_version', 'universe_map');
  const totals = parseTotals(page['totals'], 'universe_map.totals');

  const rawSystems = page['systems'];
  if (!Array.isArray(rawSystems)) {
    throw new UniverseDecodeError(
      `universe_map.systems must be an array, got ${describe(rawSystems)}`,
    );
  }

  const systems = rawSystems.map((entry, index) =>
    parseSystem(entry, `universe_map.systems[${index}]`),
  );

  // §4.3.1: system_index is ascending and contiguous on every page. Catching it
  // here keeps "no gaps, no repeats" a property of the transport, so the page can
  // append pages without re-deriving it.
  for (let index = 1; index < systems.length; index += 1) {
    const previous = systems[index - 1] as StarSystemRow;
    const current = systems[index] as StarSystemRow;
    if (current.system_index !== previous.system_index + 1) {
      throw new UniverseDecodeError(
        `universe_map.systems[${index}].system_index is ${current.system_index} after ${previous.system_index}: system_index must be ascending and contiguous (contract §4.3.1)`,
      );
    }
  }

  // §4.3.1: the field is a plain Option, so it is present and null at the end of
  // the universe — including when the last page is exactly full.
  const nextCursor = readNullableCursor(page, 'next_cursor', 'universe_map');
  const truncatedPlanets = readCount(page, 'truncated_planets', 'universe_map');

  return {
    universe_seed: universeSeed,
    generator_version: generatorVersion,
    dataset_version: datasetVersion,
    totals,
    systems,
    next_cursor: nextCursor,
    truncated_planets: truncatedPlanets,
  };
}

function parseTotals(value: unknown, path: string): UniverseTotals {
  const record = requireRecord(value, path);
  return {
    systems: readCount(record, 'systems', path),
    planets: readCount(record, 'planets', path),
    full: readCount(record, 'full', path),
    reduced: readCount(record, 'reduced', path),
    aggregate: readCount(record, 'aggregate', path),
  };
}

function parseSystem(value: unknown, path: string): StarSystemRow {
  const record = requireRecord(value, path);
  const rawPlanets = record['planets'];
  if (!Array.isArray(rawPlanets)) {
    throw new UniverseDecodeError(`${path}.planets must be an array, got ${describe(rawPlanets)}`);
  }

  const planets = rawPlanets.map((entry, index) => parsePlanet(entry, `${path}.planets[${index}]`));

  // §4.3.1: planets are in ascending orbit_index (the strip is drawn in this order).
  for (let index = 1; index < planets.length; index += 1) {
    const previous = planets[index - 1] as PlanetRow;
    const current = planets[index] as PlanetRow;
    if (current.orbit_index <= previous.orbit_index) {
      throw new UniverseDecodeError(
        `${path}.planets[${index}].orbit_index is ${current.orbit_index} after ${previous.orbit_index}: planets must be in ascending orbit_index (contract §4.3.1)`,
      );
    }
  }

  return {
    system_index: readCount(record, 'system_index', path),
    world_seed: readDecimalText(record, 'world_seed', path),
    star: parseStar(record['star'], `${path}.star`),
    planets,
  };
}

function parseStar(value: unknown, path: string): StarRow {
  const record = requireRecord(value, path);
  const spectralClass = readString(record, 'spectral_class', path);
  if (!(SPECTRAL_CLASSES as readonly string[]).includes(spectralClass)) {
    throw new UniverseDecodeError(
      `${path}.spectral_class must be one of ${SPECTRAL_CLASSES.join('/')}, got "${spectralClass}"`,
    );
  }
  return {
    name: readString(record, 'name', path),
    spectral_class: spectralClass,
    luminosity_milli: readCount(record, 'luminosity_milli', path),
    age_gyr_milli: readCount(record, 'age_gyr_milli', path),
  };
}

function parsePlanet(value: unknown, path: string): PlanetRow {
  const record = requireRecord(value, path);
  const lod = readString(record, 'lod', path);
  if (!(PLANET_LODS as readonly string[]).includes(lod)) {
    throw new UniverseDecodeError(
      `${path}.lod must be one of ${PLANET_LODS.join('/')}, got "${lod}"`,
    );
  }
  const kind = readString(record, 'kind', path);
  if (!(PLANET_KINDS as readonly string[]).includes(kind)) {
    throw new UniverseDecodeError(
      `${path}.kind must be one of ${PLANET_KINDS.join('/')}, got "${kind}"`,
    );
  }

  return {
    planet_id: readNonEmptyText(record, 'planet_id', path),
    name: readString(record, 'name', path),
    orbit_index: readCount(record, 'orbit_index', path),
    lod,
    kind,
    // DECISION: an integer, kept exactly as sent. `Fixed`'s Q20 raw value is the
    // wire contract; rounding or dividing it here would be the lossy conversion
    // §4.3.2 forbids.
    mean_temperature_milli_c: readExactInteger(record, 'mean_temperature_milli_c', path),
    mass_earth_milli: readCount(record, 'mass_earth_milli', path),
    has_life: readBoolean(record, 'has_life', path),
  };
}

/** A u64 that travels as decimal text (§4.3.1): a number here already lost bits. */
function readDecimalText(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be a u64 decimal string, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new UniverseDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

function readNonEmptyText(record: Record<string, unknown>, key: string, path: string): string {
  const raw = readString(record, key, path);
  if (raw.trim() === '') {
    throw new UniverseDecodeError(`${path}.${key} must be a non-empty id, got an empty string`);
  }
  return raw;
}

/** A non-negative integer field (`u32`/`u8` on the wire, always a small number). */
function readCount(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0) {
    throw new UniverseDecodeError(
      `${path}.${key} must be a non-negative integer, got ${describe(raw)}`,
    );
  }
  return raw;
}

/**
 * An `i64` that must arrive as an exact integer (the Q20 temperature).
 *
 * `Number.isSafeInteger` refuses a value JS cannot hold exactly, which is the
 * only case where a wire `i64` could be silently altered in transit.
 */
function readExactInteger(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isSafeInteger(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be an exact integer (Fixed Q20 raw), got ${describe(raw)}`,
    );
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new UniverseDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
  }
  return raw;
}

function readNullableCursor(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §4.3.1: a plain Option)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string' || !/^s[1-9]\d*$/.test(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be null or "s<system_index>", got ${describe(raw)}`,
    );
  }
  return raw;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, unknown>;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  const record = asRecord(value);
  if (record === null) {
    throw new UniverseDecodeError(`${what} must be an object, got ${describe(value)}`);
  }
  return record;
}

/** Short, safe rendering of an unexpected value for a decode error message. */
function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (Array.isArray(value)) {
    return 'array';
  }
  return typeof value;
}