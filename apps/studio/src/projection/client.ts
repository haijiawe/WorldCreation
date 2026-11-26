/**
 * The single transport seam for world projections.
 *
 * The page and the panels only ever see `WorldProjectionClient`; `invoke` is
 * called in exactly one place (here) so tests can inject a stub instead of
 * mocking the Tauri bridge, and so swapping the wire command later (or adding
 * an in-process client for the browser dev server) does not touch the UI.
 *
 * The wire DTOs are NOT declared here: `ProjectionRequest`, `ProjectionPage`,
 * `ProjectionRow` (`WorldOverviewRow | BeingRow | EventRow`), `WorldSummary` and
 * `ProjectionView` come from `@worldcreation/contracts`, generated from the Rust
 * DTOs in `crates/app-api` by `just generate` (contract §5.3). A hand-written
 * copy is how the previous placeholder drifted from the frozen table, so the
 * imports below are the only definition of those shapes in this app.
 *
 * Wire commands and argument shapes (contract §5.3):
 *
 *   invoke('list_worlds')
 *     -> WorldSummary[]
 *
 *   invoke('projection_query', { world_id, view, cursor, limit })
 *     -> ProjectionPage
 *
 * `world_id` is mandatory (§5.3 rule 1: `docs/07` §3 requires the query key to
 * contain it, otherwise the page cannot scope a query to the selected world).
 * A request without one is refused here — as a typed `INVALID_ARGUMENT`
 * failure — instead of being sent with an empty string, because an empty id
 * would either be rejected by the backend after a round trip or, worse, select
 * whatever world the backend defaults to.
 *
 * Decoding rules this file enforces (each one pinned by `client.test.ts`):
 *
 * - Every u64 (`revision`, `tick`, `sequence`) must arrive as a decimal STRING.
 *   A JSON number is rejected instead of coerced: by the time a number reaches
 *   JS the precision above 2^53 is already gone, and silently stringifying it
 *   would make a corrupt page look valid.
 * - `next_cursor` and `projection_hash` must be PRESENT and are `string | null`
 *   (§5.3 rule 5: the fields are plain `Option`s without `skip_serializing_if`,
 *   so an absent cursor is serialized as `null`, never omitted).
 * - A successful page always has `reset: false`; §5.3 rule 6/7 deliver a reset
 *   page only inside a `STALE_REVISION` error's `details.page`, so a success
 *   envelope claiming `reset: true` is a contract violation.
 * - The envelope `world_id`/`view` must name the world and view that were
 *   requested: a mismatched id could mix two worlds on one screen (rule 1).
 * - Entity ids (`world_id`, `being_id`, `location_id`, `subject_id`) are opaque
 *   text — 32-char lowercase hex for worlds, 26-char uppercase base32 for
 *   entities (§5.3's table). They are kept verbatim and never parsed as numbers.
 * - `EventRow.summary` is opaque display text; nothing here splits or parses it.
 */
import { invoke } from '@tauri-apps/api/core';
import {
  ErrorCode,
  type BeingRow,
  type CalendarFields,
  type EventRow,
  type ProjectionPage,
  type ProjectionRequest,
  type ProjectionRow,
  type ProjectionView,
  type WorldOverviewRow,
  type WorldSummary,
} from '@worldcreation/contracts';

/** The projection command the world page uses for every view. */
export const PROJECTION_QUERY_COMMAND = 'projection_query';

/** The world-listing command: the page's real entry point (contract §5.3 rule 11). */
export const LIST_WORLDS_COMMAND = 'list_worlds';

/**
 * A page whose `rows` array is narrowed to one view's row type.
 *
 * `ProjectionPage` in the generated bindings carries the `ProjectionRow` union
 * because the wire has one `rows` field for all three views. This alias only
 * narrows that field for the view that was requested — it adds no fields and
 * restates no wire rules, so the generated DTO stays the single source of truth.
 */
export type ProjectionPageOf<Row extends ProjectionRow> = Omit<ProjectionPage, 'rows'> & {
  readonly rows: Row[];
};

/**
 * Caller-facing options for one projection request.
 *
 * This is the camelCase, view-less projection of the generated `ProjectionRequest`
 * (the method already fixes `view`, and `cursor`/`limit` are optional here so a
 * caller asks for "the first page" by simply omitting them). It is not a copy of
 * the wire DTO: `buildWireRequest` constructs the generated type field by field.
 *
 * `worldId` is not optional and not nullable: every view is scoped to exactly one
 * world. `null` here would have to mean "some world", which is the ambiguity the
 * contract removed.
 */
export interface ProjectionQueryOptions {
  /** World the query is scoped to; the client refuses an empty one. */
  readonly worldId: string;
  /** `null`/omitted asks for the first page; otherwise a previous `next_cursor` verbatim. */
  readonly cursor?: string | null;
  /** Requested page size; omitted sends `null` and the backend applies its default (100, max 500). */
  readonly limit?: number | null;
}

/**
 * Read-only projection client. Deliberately explicit methods instead of one
 * generic `query(view)`: it keeps the row type of each view checked at the call
 * site and keeps the fake clients in tests free of casts.
 */
export interface WorldProjectionClient {
  /** Every world the backend knows about; the page selects one of them. */
  listWorlds(): Promise<WorldSummary[]>;
  queryWorldOverview(options: ProjectionQueryOptions): Promise<ProjectionPageOf<WorldOverviewRow>>;
  queryBeings(options: ProjectionQueryOptions): Promise<ProjectionPageOf<BeingRow>>;
  queryEvents(options: ProjectionQueryOptions): Promise<ProjectionPageOf<EventRow>>;
}

/**
 * A projection payload did not match the frozen DTO.
 *
 * Distinct from a transport `ApiError`: retrying the same request cannot fix a
 * schema mismatch, so `projection/errors.ts` maps this to a not-retryable
 * failure with its own explanation.
 */
export class ProjectionDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ProjectionDecodeError';
  }
}

/**
 * A request the client refused to send because it was missing `world_id`
 * (contract §5.3 rule 1: missing `world_id` → `INVALID_ARGUMENT`).
 *
 * This is the client-side half of that rule: the wire never sees the request,
 * and the failure reaches the page through the same five-state UI as a backend
 * `INVALID_ARGUMENT` (`projection/errors.ts` maps it to that copy). It is a
 * programming error, not a transient one, so it is not retryable.
 */
export class ProjectionRequestError extends Error {
  readonly code: ErrorCode = ErrorCode.InvalidArgument;

  constructor(message: string) {
    super(message);
    this.name = 'ProjectionRequestError';
  }
}

/**
 * The one place a projection request is checked before it is sent or served.
 *
 * Returns the trimmed id (world ids are opaque, they never carry surrounding
 * whitespace, so trimming only hardens the guard) and throws
 * `ProjectionRequestError` for anything empty. Both the Tauri client and the
 * mock client call this, so a test double cannot be more permissive than the
 * real transport.
 */
export function requireWorldId(worldId: string): string {
  if (typeof worldId !== 'string' || worldId.trim() === '') {
    throw new ProjectionRequestError(
      'projection_query called without world_id: every projection request must be scoped to one world (contract §5.3 rule 1)',
    );
  }
  return worldId.trim();
}

/**
 * Builds the frozen command arguments from the caller's options.
 *
 * The result is the generated `ProjectionRequest` itself, so a change to the
 * wire DTO is a compile error here instead of a silently different payload.
 * `world_overview` takes no cursor (§5.3's table: it is the single fixed row of
 * the world, not a paginated view), so a cursor for it is refused locally.
 */
function buildWireRequest(
  view: ProjectionView,
  options: ProjectionQueryOptions,
): ProjectionRequest {
  const cursor = options.cursor ?? null;
  if (view === 'world_overview' && cursor !== null) {
    throw new ProjectionRequestError(
      'world_overview takes no cursor: it returns the single overview row of the world (contract §5.3)',
    );
  }
  return {
    world_id: requireWorldId(options.worldId),
    view,
    cursor,
    limit: options.limit ?? null,
  };
}

/** Production client: one thin `invoke` per command, decoded and type-guarded. */
export function createTauriClient(): WorldProjectionClient {
  const fetchPage = async <Row extends ProjectionRow>(
    view: ProjectionView,
    options: ProjectionQueryOptions,
    parse: (value: unknown) => ProjectionPageOf<Row>,
  ): Promise<ProjectionPageOf<Row>> => {
    const request = buildWireRequest(view, options);
    const raw = await invoke<unknown>(PROJECTION_QUERY_COMMAND, request);
    const page = parse(raw);
    // §5.3 rule 1: a page must belong to the world that was asked for. The
    // decoder already checks that the field is a string; this checks identity.
    if (page.world_id !== request.world_id) {
      throw new ProjectionDecodeError(
        `${view}.world_id is ${page.world_id} but the request was scoped to ${request.world_id}`,
      );
    }
    return page;
  };

  return {
    async listWorlds() {
      const raw = await invoke<unknown>(LIST_WORLDS_COMMAND);
      return parseWorldSummaries(raw);
    },
    queryWorldOverview(options) {
      return fetchPage('world_overview', options, (raw) =>
        parseProjectionPage('world_overview', raw),
      );
    },
    queryBeings(options) {
      return fetchPage('being_list', options, (raw) => parseProjectionPage('being_list', raw));
    },
    queryEvents(options) {
      return fetchPage('event_feed', options, (raw) => parseProjectionPage('event_feed', raw));
    },
  };
}

/** Deterministic in-memory data for a mock client. Never persisted. */
export interface MockProjectionData {
  /** Worlds `listWorlds` reports; empty means "the backend has no world yet". */
  worlds?: WorldSummary[];
  /** Envelope revision as a u64 decimal string (never a number). */
  revision?: string;
  overview?: WorldOverviewRow[];
  beings?: BeingRow[];
  events?: EventRow[];
  /** Server-side cap applied on top of the requested limit. */
  pageSize?: number;
}

/**
 * Test/dev-only client over in-memory arrays.
 *
 * It exists so component tests exercise real pagination (cursor in, next cursor
 * out) without touching Tauri. It is not a source of truth and must never be
 * used to fabricate world state in production code paths.
 *
 * `worlds` defaults to `[]` on purpose: a world only exists in a test if the
 * test declares it, so the "no world yet" branch cannot be masked by fixtures
 * the page does not control.
 */
export function createMockClient(data: MockProjectionData = {}): WorldProjectionClient {
  const worlds = data.worlds ?? [];
  const revision = data.revision ?? '1';
  const overview = data.overview ?? [];
  const beings = data.beings ?? [];
  const events = data.events ?? [];
  const pageSize = data.pageSize ?? 20;

  const pageOf = <Row extends ProjectionRow>(
    view: ProjectionView,
    rows: readonly Row[],
    options: ProjectionQueryOptions,
  ): ProjectionPageOf<Row> => {
    // Same guard as the real transport, so a test cannot paper over a missing id.
    const request = buildWireRequest(view, options);
    const start = request.cursor === null ? 0 : cursorOffset(request.cursor);
    const cap = Math.max(1, Math.min(pageSize, request.limit ?? pageSize));
    // `world_overview` is the single-row view: one row, no cursor, no paging.
    const slice = view === 'world_overview' ? rows.slice(0, 1) : rows.slice(start, start + cap);
    const end = start + cap;
    return {
      world_id: request.world_id,
      view,
      revision,
      reset: false,
      rows: [...slice],
      next_cursor: view !== 'world_overview' && end < rows.length ? String(end) : null,
      projection_hash: null,
    };
  };

  return {
    async listWorlds() {
      return [...worlds];
    },
    async queryWorldOverview(options) {
      return pageOf('world_overview', overview, options);
    },
    async queryBeings(options) {
      return pageOf('being_list', beings, options);
    },
    async queryEvents(options) {
      return pageOf('event_feed', events, options);
    },
  };
}

/**
 * Opaque-cursor decoding for the mock only: the real client never parses it.
 * Anything unexpected restarts at the first page rather than throwing.
 */
function cursorOffset(cursor: string | null): number {
  if (cursor === null) {
    return 0;
  }
  return /^\d+$/.test(cursor) ? Number(cursor) : 0;
}

/**
 * Decodes the `list_worlds` payload (contract §5.3 rule 11).
 *
 * The backend returns a bare array, so a `{ worlds: [...] }` envelope or a
 * single object is a contract mismatch, not something to paper over.
 */
export function parseWorldSummaries(value: unknown): WorldSummary[] {
  if (!Array.isArray(value)) {
    throw new ProjectionDecodeError(`list_worlds payload must be an array, got ${describe(value)}`);
  }
  return value.map((entry, index) => {
    const path = `list_worlds[${index}]`;
    const record = requireRecord(entry, path);
    return {
      world_id: readId(record, 'world_id', path),
      name: readString(record, 'name', path),
      tick: readU64Text(record, 'tick', path),
      revision: readU64Text(record, 'revision', path),
    };
  });
}

/** Decodes `world_overview` rows; the overloads select the row type per view. */
export function parseProjectionPage(
  view: 'world_overview',
  value: unknown,
): ProjectionPageOf<WorldOverviewRow>;
export function parseProjectionPage(view: 'being_list', value: unknown): ProjectionPageOf<BeingRow>;
export function parseProjectionPage(view: 'event_feed', value: unknown): ProjectionPageOf<EventRow>;
export function parseProjectionPage(
  view: ProjectionView,
  value: unknown,
): ProjectionPageOf<ProjectionRow> {
  const envelope = requireRecord(value, `${view} page`);

  // §5.3 rule 3: the envelope names its world and view. A page that names a
  // different view than the one asked for cannot be decoded with these parsers.
  const wireView = readString(envelope, 'view', view);
  if (wireView !== view) {
    throw new ProjectionDecodeError(
      `${view}.view must be "${view}", got ${describe(wireView)} (${String(wireView)})`,
    );
  }
  const worldId = readId(envelope, 'world_id', view);

  // DECISION (contract §5.3 rule 3): the envelope `revision` is a u64 decimal
  // STRING, exactly like the row-level ones. A numeric revision is REJECTED
  // rather than coerced, because a number above 2^53 has already lost precision
  // and coercing it would launder that loss into a "valid" page. Pinned by
  // `client.test.ts`: "rejects an envelope revision that arrived as a number
  // (strict, no coercion)".
  const revision = readU64Text(envelope, 'revision', view);

  // §5.3 rule 6: a first page (no cursor) always has `reset: false`, and rule 7
  // delivers a `reset: true` page only inside a `STALE_REVISION` error's
  // `details.page` — never as a successful page. Accepting it here would mean
  // silently trusting a success envelope that contradicts the contract.
  const reset = readBoolean(envelope, 'reset', view);
  if (reset) {
    throw new ProjectionDecodeError(
      `${view}.reset must be false on a successful page (contract §5.3 rule 6/7: a reset page arrives only inside a STALE_REVISION error's details.page)`,
    );
  }

  const rawRows = envelope['rows'];
  if (!Array.isArray(rawRows)) {
    throw new ProjectionDecodeError(`${view}.rows must be an array, got ${describe(rawRows)}`);
  }
  // §5.3 rule 4: `rows` is the only row carrier, and world_overview is clamped
  // to its single row.
  if (view === 'world_overview' && rawRows.length > 1) {
    throw new ProjectionDecodeError(
      `${view}.rows must hold at most one row, got ${rawRows.length} (contract §5.3 rule 4)`,
    );
  }

  const rows = rawRows.map((row, index) => {
    const path = `${view}.rows[${index}]`;
    if (view === 'world_overview') {
      return parseOverviewRow(row, path);
    }
    if (view === 'being_list') {
      return parseBeingRow(row, path);
    }
    return parseEventRow(row, path);
  });

  // §5.3 rule 5/10: both fields are always present and may be null.
  const nextCursor = readNullableString(envelope, 'next_cursor', view);
  const projectionHash = readNullableString(envelope, 'projection_hash', view);

  return {
    world_id: worldId,
    view: wireView,
    revision,
    reset,
    rows,
    next_cursor: nextCursor,
    projection_hash: projectionHash,
  };
}

function parseOverviewRow(value: unknown, path: string): WorldOverviewRow {
  const row = requireRecord(value, path);
  return {
    world_id: readId(row, 'world_id', path),
    name: readString(row, 'name', path),
    tick: readU64Text(row, 'tick', path),
    revision: readU64Text(row, 'revision', path),
    being_count: readFiniteNumber(row, 'being_count', path),
    alive_count: readFiniteNumber(row, 'alive_count', path),
    location_count: readFiniteNumber(row, 'location_count', path),
    calendar: parseCalendar(row['calendar'], `${path}.calendar`),
  };
}

function parseCalendar(value: unknown, path: string): CalendarFields {
  const record = requireRecord(value, path);
  return {
    year: readFiniteNumber(record, 'year', path),
    day_of_year: readFiniteNumber(record, 'day_of_year', path),
    hour: readFiniteNumber(record, 'hour', path),
    minute: readFiniteNumber(record, 'minute', path),
  };
}

function parseBeingRow(value: unknown, path: string): BeingRow {
  const row = requireRecord(value, path);
  return {
    being_id: readId(row, 'being_id', path),
    name: readString(row, 'name', path),
    location_id: readId(row, 'location_id', path),
    location_name: readString(row, 'location_name', path),
    hunger_bp: readFiniteNumber(row, 'hunger_bp', path),
    energy_bp: readFiniteNumber(row, 'energy_bp', path),
    alive: readBoolean(row, 'alive', path),
  };
}

function parseEventRow(value: unknown, path: string): EventRow {
  const row = requireRecord(value, path);
  return {
    sequence: readU64Text(row, 'sequence', path),
    tick: readU64Text(row, 'tick', path),
    kind: readString(row, 'kind', path),
    subject_id: readId(row, 'subject_id', path),
    // 事件发生地（JOB-0087）：写入时由内核记下，可能是一个地点也可能是一个区域。
    // 只校验「要么 null、要么非空 id」，**不在这里判定它是地点还是区域**——那要拿地理表查。
    place_id: readNullableId(row, 'place_id', path),
    place_name: readNullableString(row, 'place_name', path),
    // Opaque display text (§5.3): rendered verbatim, never split or parsed.
    summary: readString(row, 'summary', path),
  };
}

/**
 * u64 wire fields must already be decimal strings. A number here means the
 * sender already lost precision (or the generator changed), so it is rejected
 * instead of being silently stringified.
 */
function readU64Text(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new ProjectionDecodeError(
      `${path}.${key} must be a u64 decimal string, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new ProjectionDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

/**
 * Entity ids are opaque text with a fixed wire format (§5.3's table): 32-char
 * lowercase hex for worlds, 26-char uppercase base32 for beings/locations/
 * subjects. They are validated only as non-empty text and kept verbatim — an id
 * is never parsed as a number and never reformatted for display.
 */
function readId(record: Record<string, unknown>, key: string, path: string): string {
  const raw = readString(record, key, path);
  if (raw.trim() === '') {
    throw new ProjectionDecodeError(`${path}.${key} must be a non-empty id, got an empty string`);
  }
  return raw;
}

/** 可空的实体 id：`null` 与「已省略」不是一回事，但只要求非空文本。 */
function readNullableId(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  const raw = readNullableString(record, key, path);
  if (raw === null) {
    return null;
  }
  if (raw.trim() === '') {
    throw new ProjectionDecodeError(`${path}.${key} must be a non-empty id or null`);
  }
  return raw;
}

/**
 * §5.3 rule 5/10: `next_cursor` and `projection_hash` are plain `Option`s without
 * `skip_serializing_if`, so they are always present and `null` when empty. A
 * missing field means an older/hand-rolled sender, which is a contract mismatch
 * — but a string is accepted for `projection_hash` so the future fingerprint
 * (rule 10, always `null` in this batch) needs no client change.
 */
function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new ProjectionDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 rule 5/10)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string') {
    throw new ProjectionDecodeError(
      `${path}.${key} must be a string or null, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readFiniteNumber(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isFinite(raw)) {
    throw new ProjectionDecodeError(`${path}.${key} must be a finite number, got ${describe(raw)}`);
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new ProjectionDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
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
    throw new ProjectionDecodeError(`${what} must be an object, got ${describe(value)}`);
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