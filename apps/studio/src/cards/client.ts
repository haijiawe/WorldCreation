/**
 * Transport for the card read path (`list_character_cards` / `get_character_card`, JOB-0027).
 *
 * A card is a *portable derived artifact*: it lands in
 * `<data_dir>/worlds/<world_id>/cards/character-<card_id>/` next to the save, never inside
 * it, and `state_hash` does not cover it. That is why the types below are their own module
 * rather than a projection row: a card is something the world *exported*, not something the
 * world *is*.
 *
 * Wire shape (frozen for this job; see `jobs/JOB-0027-card-ui/contract.md`):
 *
 *   list_character_cards(world_id) ->
 *     { world_id, total, unreadable, correlation_id,
 *       cards: [{ card_id, readable, name, epithet, created_by, being_bound, problem }] }
 *
 *   get_character_card(world_id, card_id) ->
 *     { card: { schema_version, card_id, name, epithet, description, tags, being_id,
 *               created_by },
 *       report: { manifest_schema_version, card_schema_version, export_kind, world_id,
 *                 card_id, directory, content_hash, created, being_bound, warnings,
 *                 correlation_id } }
 *
 * Why hand-written: `packages/contracts` is generated from the Rust DTO list, and the card
 * DTOs are not in it (`just check-generated` must stay byte-identical). Exactly as JOB-0025
 * did for the narrative batch, the shapes are declared here and validated at runtime, so a
 * drift between Rust and TypeScript surfaces as a decode failure instead of a panel that
 * quietly shows the wrong text.
 *
 * What the decoder enforces beyond "the field has the right type":
 *
 *   * `total` counts the rows and `unreadable` counts the unreadable ones. A list that
 *     disagrees is not a list with a cosmetic bug: one of the two numbers is lying about how
 *     many cards exist, and the panel's "N 张卡片，其中 M 张读不出来" line would be wrong.
 *   * a readable row must carry its text (`name`, `created_by`) and no `problem`; an
 *     unreadable row must carry a `problem`. This is app-api's own invariant, restated here
 *     so that "silently dropped" or "blank name invented" cannot pass as valid wire data.
 */
import { invoke } from '@tauri-apps/api/core';

import { draftProblems } from './cardLimits';

/** The list command (host `list_character_cards`, CAP-079). */
export const LIST_CARDS_COMMAND = 'list_character_cards';

/** The single-card command (host `get_character_card`, CAP-079). */
export const GET_CARD_COMMAND = 'get_character_card';

/**
 * The create command (host `create_character_card`, CAP-079 / JOB-0052).
 *
 * Until this batch the host could create a card and no page ever called it: eighteen commands were
 * registered, seven of them had no call site at all, and a card could only appear if some other
 * tool wrote `cards/` by hand. The name is spelled once, here, so the client and its test cannot
 * disagree about it.
 */
export const CREATE_CARD_COMMAND = 'create_character_card';
/** The export command (host `export_character_card`, CAP-079 / JOB-0053). */
export const EXPORT_CARD_COMMAND = 'export_character_card';
/** The import command (host `import_character_card`, CAP-079 / JOB-0053). */
export const IMPORT_CARD_COMMAND = 'import_character_card';

/** A card id as app-api spells it: 32 uppercase base32 characters (`A`-`Z`, `2`-`7`). */
export const CARD_ID_PATTERN = /^[A-Z2-7]{32}$/;

/** A sha256 digest as app-api spells it: 64 lowercase hex digits. */
const SHA256_PATTERN = /^[0-9a-f]{64}$/;

/**
 * One row of the list: what the panel can show without reading the card file.
 *
 * `readable` is the row's own verdict. When it is `false` there is no text to show — not an
 * empty string, but no text at all — and `problem` names why, so the panel can mark the row
 * instead of dropping it.
 */
export interface CharacterCardSummary {
  readonly card_id: string;
  readonly readable: boolean;
  /** The card's `name`, or `null` when the card does not read. */
  readonly name: string | null;
  /** The card's `epithet`, or `null` (also when it has none). */
  readonly epithet: string | null;
  /** The card's provenance word (`manual` / `ai`), or `null` when unreadable. */
  readonly created_by: string | null;
  /** Does the card name a being the world currently holds? */
  readonly being_bound: boolean;
  /**
   * Why the card does not read: a frozen card reason word from `CARD_REASONS`, or an
   * `ErrorCode` spelling when the failure had no card reason (both closed vocabularies).
   * `null` exactly when `readable`.
   */
  readonly problem: string | null;
}

/** The list payload (`CharacterCardList` in app-api). */
export interface CharacterCardList {
  readonly world_id: string;
  /** Number of card directories found; equals `cards.length`. */
  readonly total: number;
  /** Number of those rows with `readable: false`. */
  readonly unreadable: number;
  /** Rows in `card_id` ascending order. */
  readonly cards: readonly CharacterCardSummary[];
  readonly correlation_id: string;
}

/** The stored document, verbatim: every text field here came out of `card.json`. */
export interface CharacterCard {
  readonly schema_version: number;
  readonly card_id: string;
  readonly name: string;
  readonly epithet: string | null;
  readonly description: string;
  readonly tags: readonly string[];
  readonly being_id: string | null;
  readonly created_by: string;
}

/** The manifest facts the detail view shows beside the text. */
export interface CharacterCardReport {
  readonly manifest_schema_version: number;
  readonly card_schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly card_id: string;
  readonly directory: string;
  readonly content_hash: string;
  readonly created: boolean;
  readonly being_bound: boolean;
  readonly warnings: readonly string[];
  readonly correlation_id: string;
}

/** One verified card: the document plus the report that proves it was verified. */
export interface CharacterCardView {
  readonly card: CharacterCard;
  readonly report: CharacterCardReport;
}

/**
 * The draft a caller submits: the frozen `CharacterCardDraft` shape.
 *
 * The limits are repeated here rather than imported because the card DTOs are deliberately not in
 * `packages/contracts` (see the module header): there is no generated type to import, and adding
 * one would change `just check-generated`. Each number names the Rust constant it mirrors; the
 * panel refuses what the host would refuse, so an over-long name does not become a round-trip.
 */
export interface CharacterCardDraft {
  readonly name: string;
  readonly epithet?: string;
  readonly description: string;
  readonly tags?: readonly string[];
  readonly being_id?: string;
  readonly created_by: 'manual' | 'ai';
}

/**
 * The five draft limits live in `cardLimits.ts` — one home, shared by this module and both forms.
 *
 * They are re-exported here because this is the module the wire shape is read from, and a caller
 * that mirrors the host's limits is already reading `CharacterCardDraft` from this file. The values
 * themselves are not spelled again: `CardCreateForm`'s `maxLength` and `CardEditForm`'s counter
 * read the same table, so the two forms cannot disagree with the transport about "too long".
 */
export {
  MAX_DESCRIPTION_BYTES,
  MAX_EPITHET_BYTES,
  MAX_NAME_BYTES,
  MAX_TAGS,
  MAX_TAG_BYTES,
} from './cardLimits';

/** What the create command asks for: one world plus one draft. */
export interface CreateCardOptions {
  readonly worldId: string;
  readonly draft: CharacterCardDraft;
}

/** What the list asks for: always one world, never "the world on screen". */
export interface CardsListOptions {
  readonly worldId: string;
}

/** What the detail asks for: one card in one world. */
export interface CardDetailOptions {
  readonly worldId: string;
  readonly cardId: string;
}

export interface CardsClient {
  listCards(options: CardsListOptions): Promise<CharacterCardList>;
  getCard(options: CardDetailOptions): Promise<CharacterCardView>;
  /** Creates one card and returns the verified report for it. */
  createCard(options: CreateCardOptions): Promise<CharacterCardReport>;
  /** Writes one stored card out to `destination`, as a verified artifact directory. */
  exportCard(options: CardExportOptions): Promise<CharacterCardReport>;
  /** Reads a card artifact directory back into this world's `cards/`. */
  importCard(options: CardImportOptions): Promise<CharacterCardReport>;
}

/** Where to write one card, and which card. */
export interface CardExportOptions {
  readonly worldId: string;
  readonly cardId: string;
  readonly destination: string;
}

/** Which artifact directory to read, into which world. */
export interface CardImportOptions {
  readonly worldId: string;
  readonly source: string;
}

/** A payload that does not match the frozen shape above. */
export class CardsDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CardsDecodeError';
  }
}

/** A request the client refused before it left the page. */
export class CardsRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CardsRequestError';
  }
}

/** The command arguments: the frozen snake_case parameter names. */
interface ListWireRequest {
  readonly [key: string]: unknown;
  world_id: string;
}

interface GetWireRequest {
  readonly [key: string]: unknown;
  world_id: string;
  card_id: string;
}

/**
 * Validates the world id a caller passed.
 *
 * The host declares `world_id: String` (not `Option<String>`), so unlike the narrative query
 * this command has no "current world" shorthand: an empty id is a request error, not a
 * request for the world on screen.
 */
function requireWorldId(worldId: string): string {
  const trimmed = worldId.trim();
  if (trimmed === '') {
    throw new CardsRequestError(
      'worldId is empty: the card list is always scoped to one world (contract §2)',
    );
  }
  return trimmed;
}

/** Validates a card id before it reaches the host. */
function requireCardId(cardId: string): string {
  const trimmed = cardId.trim();
  if (!CARD_ID_PATTERN.test(trimmed)) {
    throw new CardsRequestError(
      `cardId ${describe(cardId)} is not a card identifier: 32 uppercase base32 characters (contract §2)`,
    );
  }
  return trimmed;
}

function buildListRequest(options: CardsListOptions): ListWireRequest {
  return { world_id: requireWorldId(options.worldId) };
}

/**
 * Validates a draft against the same limits the host enforces.
 *
 * The host is still the authority — it validates every field again — but a page that lets a
 * 200-byte name leave the window has already failed the user: the refusal comes back as an
 * `INVALID_ARGUMENT` with a correlation id when the answer was available in the form.
 *
 * Returns the wire draft, with absent optionals omitted rather than sent as `null`: the host's
 * `CharacterCardDraft` uses `#[serde(default)]` on them and `deny_unknown_fields` on the struct, so
 * a `null` where an `Option` belongs is a decode error, not an empty value.
 */
function buildDraft(draft: CharacterCardDraft): Record<string, unknown> {
  // The limits are enforced by `cardLimits.draftProblems`, which both this module and the two
  // forms use: there is one rule and one set of numbers. The first problem, in the host's check
  // order, keeps exactly the message this function used to build by hand, so a log line that was
  // written against the older client still matches what the panel shows.
  const problems = draftProblems(draft);
  if (problems.length > 0) {
    throw new CardsRequestError(problems[0].message);
  }

  const wire: Record<string, unknown> = {
    name: draft.name,
    description: draft.description,
    created_by: draft.created_by,
  };

  if (draft.epithet !== undefined) {
    wire['epithet'] = draft.epithet;
  }

  if (draft.tags !== undefined) {
    wire['tags'] = [...draft.tags];
  }

  if (draft.being_id !== undefined) {
    wire['being_id'] = draft.being_id;
  }

  return wire;
}

function buildCreateRequest(options: CreateCardOptions): Record<string, unknown> {
  return {
    world_id: requireWorldId(options.worldId),
    draft: buildDraft(options.draft),
  };
}

function buildExportRequest(options: CardExportOptions): Record<string, unknown> {
  const destination = options.destination.trim();
  if (destination.length === 0) {
    throw new CardsRequestError('destination is empty: an export needs somewhere to write');
  }
  return {
    world_id: requireWorldId(options.worldId),
    card_id: requireCardId(options.cardId),
    destination,
  };
}

function buildCardImportRequest(options: CardImportOptions): Record<string, unknown> {
  const source = options.source.trim();
  if (source.length === 0) {
    throw new CardsRequestError('source is empty: an import needs an artifact directory');
  }
  return {
    world_id: requireWorldId(options.worldId),
    source,
  };
}

function buildGetRequest(options: CardDetailOptions): GetWireRequest {
  return {
    world_id: requireWorldId(options.worldId),
    card_id: requireCardId(options.cardId),
  };
}

/** Production client: one `invoke`, then a strict decode, then the echo cross-checks. */
export function createTauriCardsClient(): CardsClient {
  return {
    async listCards(options) {
      const request = buildListRequest(options);
      const raw = await invoke<unknown>(LIST_CARDS_COMMAND, request);
      const list = parseCharacterCardList(raw);
      if (list.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `cards.world_id is ${list.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return list;
    },

    async createCard(options) {
      const request = buildCreateRequest(options);
      const raw = await invoke<unknown>(CREATE_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      // The same echo discipline as the two reads: a report for another world is a transport or
      // wiring bug, and showing it would put one world's card facts under another world's panel.
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      // `created: false` is not a failure: the card id is derived from the draft's content, so
      // creating the same card twice finds an identical artifact and the host reports that it
      // wrote nothing. Treating it as an error would turn the second press of a button into a
      // decode failure, which is the opposite of what the host's idempotence is for.
      return report;
    },

    async exportCard(options) {
      const request = buildExportRequest(options);
      const raw = await invoke<unknown>(EXPORT_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (report.card_id !== request.card_id) {
        throw new CardsDecodeError(
          `report.card_id is ${report.card_id} but the request asked for ${request.card_id}`,
        );
      }
      return report;
    },

    async importCard(options) {
      const request = buildCardImportRequest(options);
      const raw = await invoke<unknown>(IMPORT_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return report;
    },

    async getCard(options) {
      const request = buildGetRequest(options);
      const raw = await invoke<unknown>(GET_CARD_COMMAND, request);
      const view = parseCharacterCardView(raw);
      if (view.report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `card.report.world_id is ${view.report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (view.report.card_id !== request.card_id) {
        throw new CardsDecodeError(
          `card.report.card_id is ${view.report.card_id} but the request asked for ${request.card_id}`,
        );
      }
      if (view.card.card_id !== view.report.card_id) {
        throw new CardsDecodeError(
          `card.card_id is ${view.card.card_id} but its own report is for ${view.report.card_id}`,
        );
      }
      return view;
    },
  };
}

/** Deterministic data for the stub client; in memory only, never world state. */
export interface StubCardsData {
  readonly worldId?: string;
  readonly cards?: readonly CharacterCardSummary[];
  /** Verified views, keyed by card id, for the detail read. */
  readonly views?: Readonly<Record<string, CharacterCardView>>;
  /** Thrown instead of answering the list (a `ProjectionFailure` shaped rejection). */
  readonly listError?: unknown;
  /** Thrown instead of answering the detail read. */
  readonly getError?: unknown;
  /** Thrown instead of answering the create command. */
  readonly createError?: unknown;
  /** Thrown instead of answering the export command. */
  readonly exportError?: unknown;
  /** Thrown instead of answering the import command. */
  readonly importError?: unknown;
  /**
   * The report a successful create answers with.
   *
   * A stub that fabricated a report would let a panel test pass against a shape the host never
   * sends, so the caller supplies it — the same discipline the two reads follow.
   */
  readonly createReport?: CharacterCardReport;
}

/**
 * Test/dev-only client over in-memory rows.
 *
 * It applies the same request validation as the real client, so a component test cannot
 * pass by dropping a world id the production path would refuse. `listError` / `getError`
 * exist so the error and backpressure states are reachable without a desktop runtime.
 */
export function createStubCardsClient(data: StubCardsData = {}): CardsClient {
  const scopedWorldId = data.worldId ?? null;
  const cards = data.cards ?? [];
  const views = data.views ?? {};

  return {
    async listCards(options) {
      const request = buildListRequest(options);
      if (data.listError !== undefined) {
        throw data.listError;
      }
      if (scopedWorldId !== null && request.world_id !== scopedWorldId) {
        throw new CardsDecodeError(
          `cards.world_id is ${scopedWorldId} but the request was scoped to ${request.world_id}`,
        );
      }
      return {
        world_id: request.world_id,
        total: cards.length,
        unreadable: cards.filter((card) => !card.readable).length,
        cards: [...cards],
        correlation_id: 'stub-cards',
      };
    },

    async getCard(options) {
      const request = buildGetRequest(options);
      if (data.getError !== undefined) {
        throw data.getError;
      }
      const view = views[request.card_id];
      if (view === undefined) {
        // The same closed reason the host would carry for a missing card, so the
        // error mapping under test is the real one.
        throw {
          code: 'INVALID_ARGUMENT',
          message: `card ${request.card_id} is not stored in this world`,
          details: { reason: 'card-not-found' },
          correlation_id: 'stub-cards',
        };
      }
      return view;
    },

    async createCard(options) {
      const request = buildCreateRequest(options);
      if (data.createError !== undefined) {
        throw data.createError;
      }
      const report = data.createReport;
      if (report === undefined) {
        // Better a loud stub than a fabricated report: a test that wants the create path must say
        // what the host answered, or it is testing a shape the host never sends.
        throw new CardsRequestError(
          'createStubCardsClient: createCard needs createReport (or createError) in its data',
        );
      }
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return report;
    },

    async exportCard(options) {
      buildExportRequest(options);
      if (data.exportError !== undefined) {
        throw data.exportError;
      }
      if (data.createReport === undefined) {
        throw new CardsRequestError(
          'createStubCardsClient: exportCard needs createReport (or exportError) in its data',
        );
      }
      return data.createReport;
    },

    async importCard(options) {
      buildCardImportRequest(options);
      if (data.importError !== undefined) {
        throw data.importError;
      }
      if (data.createReport === undefined) {
        throw new CardsRequestError(
          'createStubCardsClient: importCard needs createReport (or importError) in its data',
        );
      }
      return data.createReport;
    },
  };
}

/** Decodes the list payload, rejecting anything that is not exactly that shape. */
export function parseCharacterCardList(value: unknown): CharacterCardList {
  const record = requireRecord(value, 'cards list');
  const cardsValue = record['cards'];
  if (!Array.isArray(cardsValue)) {
    throw new CardsDecodeError('cards.cards must be an array (contract §2)');
  }

  const cards = cardsValue.map((card, index) =>
    parseCharacterCardSummary(card, `cards[${index}]`),
  );
  const total = readU32(record, 'total', 'cards');
  if (total !== cards.length) {
    throw new CardsDecodeError(
      `cards.total is ${total} but ${cards.length} rows were returned: the list is not paged, so total must equal the row count (contract §2)`,
    );
  }

  const unreadable = readU32(record, 'unreadable', 'cards');
  const marked = cards.filter((card) => !card.readable).length;
  if (unreadable !== marked) {
    throw new CardsDecodeError(
      `cards.unreadable is ${unreadable} but ${marked} rows are marked unreadable: one of the two numbers is wrong (contract §2)`,
    );
  }

  return {
    world_id: readString(record, 'world_id', 'cards'),
    total,
    unreadable,
    cards,
    correlation_id: readString(record, 'correlation_id', 'cards'),
  };
}

function parseCharacterCardSummary(value: unknown, path: string): CharacterCardSummary {
  const record = requireRecord(value, `cards.${path}`);
  const cardId = readString(record, 'card_id', `cards.${path}`);
  const readable = readBoolean(record, 'readable', `cards.${path}`);
  const problem = readNullableString(record, 'problem', `cards.${path}`);

  if (readable && problem !== null) {
    throw new CardsDecodeError(
      `cards.${path} is readable but also carries problem ${JSON.stringify(problem)}: a readable card has nothing to report (contract §2)`,
    );
  }
  if (!readable && problem === null) {
    throw new CardsDecodeError(
      `cards.${path} is not readable but names no problem: an unreadable card must say why, or the panel would have to invent a reason (contract §2)`,
    );
  }

  const name = readNullableString(record, 'name', `cards.${path}`);
  const createdBy = readNullableString(record, 'created_by', `cards.${path}`);
  if (readable && (name === null || createdBy === null)) {
    throw new CardsDecodeError(
      `cards.${path} is readable but has no name or no created_by: a readable row always carries the card's own text (contract §2)`,
    );
  }
  if (!readable && (name !== null || createdBy !== null)) {
    throw new CardsDecodeError(
      `cards.${path} is not readable but carries text: there is no trustworthy text to show for it (contract §2)`,
    );
  }

  return {
    card_id: cardId,
    readable,
    name,
    epithet: readNullableString(record, 'epithet', `cards.${path}`),
    created_by: createdBy,
    being_bound: readBoolean(record, 'being_bound', `cards.${path}`),
    problem,
  };
}

/** Decodes the verified card payload. */
export function parseCharacterCardView(value: unknown): CharacterCardView {
  const record = requireRecord(value, 'card view');
  return {
    card: parseCharacterCard(record['card'], 'card'),
    report: parseCharacterCardReport(record['report'], 'card.report'),
  };
}

function parseCharacterCard(value: unknown, path: string): CharacterCard {
  const record = requireRecord(value, `cards.${path}`);
  const tagsValue = record['tags'];
  if (!Array.isArray(tagsValue)) {
    throw new CardsDecodeError(`cards.${path}.tags must be an array (contract §2)`);
  }
  const tags = tagsValue.map((tag, index) => {
    if (typeof tag !== 'string') {
      throw new CardsDecodeError(
        `cards.${path}.tags[${index}] must be a string, got ${describe(tag)}`,
      );
    }
    return tag;
  });

  const cardId = readString(record, 'card_id', `cards.${path}`);
  if (!CARD_ID_PATTERN.test(cardId)) {
    throw new CardsDecodeError(
      `cards.${path}.card_id must be 32 uppercase base32 characters, got ${describe(cardId)}`,
    );
  }

  return {
    schema_version: readU32(record, 'schema_version', `cards.${path}`),
    card_id: cardId,
    name: readString(record, 'name', `cards.${path}`),
    epithet: readNullableString(record, 'epithet', `cards.${path}`),
    description: readString(record, 'description', `cards.${path}`),
    tags,
    being_id: readNullableString(record, 'being_id', `cards.${path}`),
    created_by: readString(record, 'created_by', `cards.${path}`),
  };
}

function parseCharacterCardReport(value: unknown, path: string): CharacterCardReport {
  const record = requireRecord(value, `cards.${path}`);
  const contentHash = readString(record, 'content_hash', `cards.${path}`);
  if (!SHA256_PATTERN.test(contentHash)) {
    throw new CardsDecodeError(
      `cards.${path}.content_hash must be 64 lowercase hex digits (a sha256 digest), got ${describe(contentHash)}`,
    );
  }

  const warningsValue = record['warnings'];
  if (!Array.isArray(warningsValue)) {
    throw new CardsDecodeError(`cards.${path}.warnings must be an array (contract §2)`);
  }
  const warnings = warningsValue.map((warning, index) => {
    if (typeof warning !== 'string') {
      throw new CardsDecodeError(
        `cards.${path}.warnings[${index}] must be a string, got ${describe(warning)}`,
      );
    }
    return warning;
  });

  return {
    manifest_schema_version: readU32(record, 'manifest_schema_version', `cards.${path}`),
    card_schema_version: readU32(record, 'card_schema_version', `cards.${path}`),
    export_kind: readString(record, 'export_kind', `cards.${path}`),
    world_id: readString(record, 'world_id', `cards.${path}`),
    card_id: readString(record, 'card_id', `cards.${path}`),
    directory: readString(record, 'directory', `cards.${path}`),
    content_hash: contentHash,
    created: readBoolean(record, 'created', `cards.${path}`),
    being_bound: readBoolean(record, 'being_bound', `cards.${path}`),
    warnings,
    correlation_id: readString(record, 'correlation_id', `cards.${path}`),
  };
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new CardsDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new CardsDecodeError(`${path}.${key} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  const value = record[key];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new CardsDecodeError(
      `${path}.${key} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new CardsDecodeError(`${path}.${key} must be a boolean, got ${describe(value)}`);
  }
  return value;
}

/**
 * Reads an unsigned 32-bit count from a JSON number.
 *
 * `app-api` serialises `u32`/`u64` as numbers in the card DTOs, so the decoder accepts only
 * non-negative safe integers: a count beyond 2^53-1 cannot be compared exactly, and guessing
 * would be worse than saying so.
 */
function readU32(record: Record<string, unknown>, key: string, path: string): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new CardsDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number, contract §2), got ${describe(value)}`,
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
  return typeof value;
}
