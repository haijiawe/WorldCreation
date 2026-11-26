/**
 * Transport for the approval queue (`approval_submit` / `approval_list` / `approval_decide`,
 * JOB-0061).
 *
 * # Why this is its own module
 *
 * An approval is not world state and not a projection: it lives in
 * `<data_dir>/agent/` 下的审批数据库, it belongs to the *process* rather than to one world, and the
 * command that reads it (`approval_list`) takes no `world_id` at all. Folding it into the
 * projection client would have claimed it was a view of a selected world, which it is not.
 *
 * # The one invariant this module exists to protect
 *
 * **A queued approval is not a grant.** The queue records an operator's answer; turning that
 * answer into permission is a separate `AgentRuntime::grant_approval` call that this UI can
 * neither make nor see. Two consequences are enforced here, at the transport boundary, rather
 * than left to a component to remember:
 *
 *   1. `submit` may only answer `pending`. A host that answered `approved` (or `denied`) to a
 *      fresh submission has either granted by fiat or mis-addressed the reply, and either way the
 *      page must not report it as a queued request.
 *   2. `decide` may only answer the state that was asked for: `approved` for `approve`,
 *      `denied` for `deny`. A denial that came back `approved` is the exact failure mode the
 *      security doc forbids, so it is a decode error here instead of a row that reads as
 *      permission.
 *
 * # Wire shape (hand-written on purpose)
 *
 * The approval DTOs are deliberately absent from `packages/contracts` (that package is generated
 * from a frozen type list and `just check-generated` must stay byte-identical), so — exactly as
 * JOB-0025 did for the narrative batch and JOB-0027 for the cards — the shapes are declared here
 * and validated at runtime. A drift between Rust and TypeScript surfaces as a decode failure
 * instead of a panel that quietly shows the wrong text.
 *
 *   approval_submit(request)   -> ApprovalDecisionDto
 *   approval_list(limit)       -> ApprovalBatch
 *   approval_decide(request)   -> ApprovalDecisionDto
 *
 * Every field is snake_case on the wire: the host declares these structs with plain
 * `#[derive(Serialize, Deserialize)]` and the commands themselves with
 * `rename_all = "snake_case"`, so `granted_at` / `decided_at` / `audit_total` are the real names.
 * `request` is a *struct parameter*, so it travels nested: `invoke(cmd, { request: {...} })`.
 */
import { invoke } from '@tauri-apps/api/core';

/** The submit command (host `approval_submit`, CAP-075). */
export const SUBMIT_APPROVAL_COMMAND = 'approval_submit';

/** The list command (host `approval_list`, CAP-075). */
export const LIST_APPROVALS_COMMAND = 'approval_list';

/** The decide command (host `approval_decide`, CAP-075). */
export const DECIDE_APPROVAL_COMMAND = 'approval_decide';

/**
 * How many rows a page asks for when the caller names no limit.
 *
 * The host's own default is `DEFAULT_APPROVAL_LIMIT = 200` and its ceiling is
 * `MAX_APPROVAL_LIMIT = 1000`; asking for exactly the host default would make "the page shows
 * 200" indistinguishable from "the request never carried a limit". 50 is small enough that
 * `truncated` is a live signal on a busy queue and large enough to cover normal use, and it is
 * spelled here rather than left to the host so the page and its tests agree on the number.
 */
export const DEFAULT_APPROVAL_LIMIT = 50;

/** The host's ceiling (`MAX_APPROVAL_LIMIT`); a larger request is clamped, not refused. */
export const MAX_APPROVAL_LIMIT = 1000;

/**
 * The seven tool names the queue accepts.
 *
 * Frozen in `app-api` (`APPROVAL_TOOL_NAMES`) because `Approval::tool` is `&'static str`: a name
 * outside this list is refused with `details.reason = "unknown-tool"`, so the form offers the list
 * instead of letting a typo become a round-trip.
 */
export const APPROVAL_TOOLS = [
  'echo',
  'spawn_entity',
  'content_generation',
  'continuity_check',
  'research_assistant',
  'frontend_tools',
  'fetch_url',
] as const;

/** The two scope words `app-api::parse_scope` accepts, hand-matched on the host. */
export const APPROVAL_SCOPES = ['one_shot', 'repeating'] as const;

/** The four lifecycle states (`ApprovalRequestState::as_str`). `pending` is the only movable one. */
export const APPROVAL_STATES = ['pending', 'approved', 'denied', 'expired'] as const;

/**
 * The six denial reasons (`DenialReason::code`), in the host's declaration order.
 *
 * Closed on purpose: a denial must say *why*, and a free-text reason would not be greppable six
 * months later. The panel offers exactly these words.
 */
export const DENIAL_REASONS = [
  'approval_operator_declined',
  'approval_policy_forbidden',
  'approval_out_of_scope',
  'approval_risk_too_high',
  'approval_budget_spent',
  'approval_stale_world',
] as const;

export type ApprovalTool = (typeof APPROVAL_TOOLS)[number];
export type ApprovalScope = (typeof APPROVAL_SCOPES)[number];
export type ApprovalState = (typeof APPROVAL_STATES)[number];
export type DenialReason = (typeof DENIAL_REASONS)[number];
export type Decision = 'approve' | 'deny';

/**
 * The longest justification the queue accepts, in UTF-8 bytes (`MAX_NOTE_BYTES`).
 *
 * Bytes, not characters: the host counts `note.as_bytes().len()`, so a Chinese note is roughly
 * three bytes per character and a character-based `maxLength` would let the form submit something
 * the host refuses.
 */
export const MAX_NOTE_BYTES = 512;

/** One queued request, exactly as `approval_list` serialises it. */
export interface ApprovalRequest {
  readonly id: number;
  readonly tool: string;
  readonly scope: string;
  readonly granted_at: number;
  readonly expires_at: number;
  /** One of `APPROVAL_STATES`; the decoder refuses anything else. */
  readonly state: ApprovalState;
  /**
   * When the request left `pending`: set by a decision *or* by expiry.
   *
   * An `expired` row therefore carries a `decided_at` and no `denial` — the clock decided it, not
   * an operator. `null` exactly while `pending`.
   */
  readonly decided_at: number | null;
  /** The denial reason word, non-null exactly for `denied` rows. */
  readonly denial: string | null;
  /** The free text the operator is being asked about (`note`, ≤ `MAX_NOTE_BYTES`). */
  readonly note: string;
}

/**
 * One page of the queue.
 *
 * `total` / `pending` / `audit_total` count the *whole* queue and deliberately do not move with
 * `limit`, so a page of 2 rows out of 40 still says "40". `truncated` is the host's own
 * `rows.len() < total`.
 */
export interface ApprovalBatch {
  readonly rows: readonly ApprovalRequest[];
  readonly total: number;
  readonly pending: number;
  readonly audit_total: number;
  readonly truncated: boolean;
}

/** What a submit or a decide answers: one row's new state plus the queue's counters. */
export interface ApprovalDecision {
  readonly id: number;
  readonly state: ApprovalState;
  readonly denial: string | null;
  readonly total: number;
  readonly pending: number;
  readonly audit_total: number;
  /** How many requests the queue found expired at the moment of the call. */
  readonly expired: number;
}

/** What a caller asks to queue. camelCase here, snake_case on the wire. */
export interface ApprovalSubmitInput {
  readonly tool: string;
  readonly scope: string;
  readonly grantedAt: number;
  readonly expiresAt: number;
  readonly note: string;
}

/** What a caller asks to decide. `at` is the tick the decision is recorded at. */
export interface ApprovalDecideInput {
  readonly id: number;
  readonly decision: Decision;
  readonly at: number;
  /** Required for `deny`, refused by the host for `approve`. */
  readonly reason?: string;
}

/** What a caller asks to read. */
export interface ApprovalListOptions {
  readonly limit?: number;
}

/** The seam every approval panel and test uses; production is one `invoke` per call. */
export interface ApprovalClient {
  submit(input: ApprovalSubmitInput): Promise<ApprovalDecision>;
  list(options?: ApprovalListOptions): Promise<ApprovalBatch>;
  decide(input: ApprovalDecideInput): Promise<ApprovalDecision>;
}

/** A payload that does not match the frozen shape above. */
export class ApprovalDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ApprovalDecodeError';
  }
}

/** A request the client refused before it left the page. */
export class ApprovalRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ApprovalRequestError';
  }
}

/**
 * Reads a tick or a count.
 *
 * `app-api` serialises `u64` as a JSON number, so anything past `Number.MAX_SAFE_INTEGER` cannot be
 * compared exactly. Refusing it is the honest answer: a tick that silently rounded could compare
 * "inside the window" for a request that expired.
 */
function readU64(record: Record<string, unknown>, key: string, path: string): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new ApprovalDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number), got ${describe(value)}`,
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

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new ApprovalDecodeError(`${path}.${key} must be a string, got ${describe(value)}`);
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
    throw new ApprovalDecodeError(
      `${path}.${key} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new ApprovalDecodeError(`${path}.${key} must be a boolean, got ${describe(value)}`);
  }
  return value;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new ApprovalDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

/** Reads the `state` word, refusing anything the queue cannot have produced. */
export function readApprovalState(
  record: Record<string, unknown>,
  path: string,
): ApprovalState {
  const value = record['state'];
  if (typeof value !== 'string' || !(APPROVAL_STATES as readonly string[]).includes(value)) {
    throw new ApprovalDecodeError(
      `${path}.state must be one of ${APPROVAL_STATES.join(' / ')}, got ${describe(value)}`,
    );
  }
  return value as ApprovalState;
}

/**
 * Decodes one row and checks that its four state-carrying fields agree.
 *
 * The checks are the queue's own invariant restated where a lie would reach the screen:
 *
 *   * `pending` has no decision and no denial — a pending row that already carries a decision
 *     would let the page show "approved" for something nobody answered;
 *   * `approved` / `denied` / `expired` all carry `decided_at` (expiry stamps it too);
 *   * only `denied` carries a denial reason, and it must carry one — "denied" without a reason is
 *     not an explanation the operator can act on, which is why the host makes it mandatory.
 */
export function parseApprovalRequest(value: unknown, path: string): ApprovalRequest {
  const record = requireRecord(value, path);
  const state = readApprovalState(record, path);
  const decidedAt = readNullableU64(record, 'decided_at', path);
  const denial = readNullableString(record, 'denial', path);

  if (state === 'pending' && (decidedAt !== null || denial !== null)) {
    throw new ApprovalDecodeError(
      `${path} is pending but carries a decision (decided_at=${describe(decidedAt)}, denial=${describe(denial)}): a queued request has not been decided by anyone`,
    );
  }
  if (state !== 'pending' && decidedAt === null) {
    throw new ApprovalDecodeError(
      `${path} is ${state} but carries no decided_at: every terminal state is stamped with the tick it was reached`,
    );
  }
  if (state === 'denied' && denial === null) {
    throw new ApprovalDecodeError(
      `${path} is denied but names no denial reason: a refusal must say why, or the operator is left guessing`,
    );
  }
  if (state !== 'denied' && denial !== null) {
    throw new ApprovalDecodeError(
      `${path} is ${state} but carries denial ${describe(denial)}: only a denied request has one`,
    );
  }

  return {
    id: readU64(record, 'id', path),
    tool: readString(record, 'tool', path),
    scope: readString(record, 'scope', path),
    granted_at: readU64(record, 'granted_at', path),
    expires_at: readU64(record, 'expires_at', path),
    state,
    decided_at: decidedAt,
    denial,
    note: readString(record, 'note', path),
  };
}

/**
 * Decodes one page and checks the counts against the rows.
 *
 * `truncated` is not trusted as a label: it is recomputed as `rows.length < total`, which is how
 * `app-api` fills it. A page whose flag disagrees with its own numbers is a payload where at least
 * one of "N total" and "M shown" is wrong, and the panel's headline would repeat the mistake.
 */
export function parseApprovalBatch(value: unknown): ApprovalBatch {
  const record = requireRecord(value, 'approval batch');
  const rowsValue = record['rows'];
  if (!Array.isArray(rowsValue)) {
    throw new ApprovalDecodeError('approval batch.rows must be an array');
  }
  const rows = rowsValue.map((row, index) => parseApprovalRequest(row, `approval batch.rows[${index}]`));

  const total = readU64(record, 'total', 'approval batch');
  const pending = readU64(record, 'pending', 'approval batch');
  const auditTotal = readU64(record, 'audit_total', 'approval batch');
  const truncated = readBoolean(record, 'truncated', 'approval batch');

  if (rows.length > total) {
    throw new ApprovalDecodeError(
      `approval batch returned ${rows.length} rows but claims total=${total}: a page cannot be larger than the queue`,
    );
  }
  if (pending > total) {
    throw new ApprovalDecodeError(
      `approval batch claims pending=${pending} of total=${total}: more requests wait than exist`,
    );
  }
  if (auditTotal < total) {
    throw new ApprovalDecodeError(
      `approval batch claims audit_total=${auditTotal} for total=${total}: every request is audited when it is queued`,
    );
  }
  if (truncated !== (rows.length < total)) {
    throw new ApprovalDecodeError(
      `approval batch says truncated=${truncated} but returned ${rows.length} of ${total} rows`,
    );
  }

  return { rows, total, pending, audit_total: auditTotal, truncated };
}

/** Decodes one submit/decide answer. */
export function parseApprovalDecision(value: unknown): ApprovalDecision {
  const record = requireRecord(value, 'approval decision');
  const state = readApprovalState(record, 'approval decision');
  const denial = readNullableString(record, 'denial', 'approval decision');

  if ((state === 'denied') !== (denial !== null)) {
    throw new ApprovalDecodeError(
      `approval decision is ${state} with denial ${describe(denial)}: only a denied request carries a reason, and every denied one does`,
    );
  }

  const total = readU64(record, 'total', 'approval decision');
  const pending = readU64(record, 'pending', 'approval decision');
  const auditTotal = readU64(record, 'audit_total', 'approval decision');
  const expired = readU64(record, 'expired', 'approval decision');
  if (pending > total) {
    throw new ApprovalDecodeError(
      `approval decision claims pending=${pending} of total=${total}: more requests wait than exist`,
    );
  }
  if (expired > total) {
    throw new ApprovalDecodeError(
      `approval decision claims expired=${expired} of total=${total}: more requests expired than exist`,
    );
  }

  return {
    id: readU64(record, 'id', 'approval decision'),
    state,
    denial,
    total,
    pending,
    audit_total: auditTotal,
    expired,
  };
}

/**
 * Refuses a limit the host would have to clamp or invent.
 *
 * `None`/`0` both mean "the host default" on the Rust side, and a value past 1000 is clamped —
 * both silently change what the caller asked for. The page passes an explicit positive limit, so a
 * zero or a negative number here is a bug in the caller, not a user gesture to absorb.
 */
function requireLimit(limit: number | undefined): number {
  if (limit === undefined) {
    return DEFAULT_APPROVAL_LIMIT;
  }
  if (!Number.isSafeInteger(limit) || limit < 1) {
    throw new ApprovalRequestError(
      `limit must be a positive integer, got ${String(limit)}: 0 makes the host fall back to its own default and hides what the page asked for`,
    );
  }
  return Math.min(limit, MAX_APPROVAL_LIMIT);
}

/** UTF-8 byte length, so a note limit counted in bytes is enforced in bytes. */
export function noteByteLength(note: string): number {
  return new TextEncoder().encode(note).length;
}

/**
 * Validates a submission against the rules the host enforces, before any `invoke`.
 *
 * The host is still the authority — it validates everything again — but a window the page can
 * already see is closed should not become a round-trip: the refusal comes back as an
 * `INVALID_ARGUMENT` with a correlation id when the answer was available in the form.
 */
function buildSubmitRequest(input: ApprovalSubmitInput): Record<string, unknown> {
  if (!(APPROVAL_TOOLS as readonly string[]).includes(input.tool)) {
    throw new ApprovalRequestError(
      `tool ${describe(input.tool)} is not one of the seven names the queue accepts (${APPROVAL_TOOLS.join(', ')})`,
    );
  }
  if (!(APPROVAL_SCOPES as readonly string[]).includes(input.scope)) {
    throw new ApprovalRequestError(
      `scope ${describe(input.scope)} is not a scope: the wire words are ${APPROVAL_SCOPES.join(' / ')}`,
    );
  }
  if (!Number.isSafeInteger(input.grantedAt) || input.grantedAt < 0) {
    throw new ApprovalRequestError('grantedAt must be a non-negative integer tick');
  }
  if (!Number.isSafeInteger(input.expiresAt) || input.expiresAt < 0) {
    throw new ApprovalRequestError('expiresAt must be a non-negative integer tick');
  }
  if (input.expiresAt <= input.grantedAt) {
    throw new ApprovalRequestError(
      `the approval window is empty: expiresAt (${String(input.expiresAt)}) must be after grantedAt (${String(input.grantedAt)}); the host refuses this with reason "empty-window"`,
    );
  }
  if (noteByteLength(input.note) > MAX_NOTE_BYTES) {
    throw new ApprovalRequestError(
      `note is ${String(noteByteLength(input.note))} bytes and the limit is ${String(MAX_NOTE_BYTES)} (UTF-8 bytes; one Chinese character is usually 3)`,
    );
  }

  return {
    // snake_case on the wire: the host declares this struct without a serde rename and the
    // command with `rename_all = "snake_case"`. Camel-case keys would arrive as missing fields.
    request: {
      tool: input.tool,
      granted_at: input.grantedAt,
      expires_at: input.expiresAt,
      scope: input.scope,
      note: input.note,
    },
  };
}

/**
 * Validates a decision, and keeps the reason on the side the host requires it.
 *
 * `reason` is omitted (not `null`) for `approve`: the host's field is `Option<String>` and passes
 * `Some(reason)` straight to the queue, which refuses `UnexpectedReason` for an approval. Sending a
 * present-but-null value would be a decode error rather than "no reason".
 */
function buildDecideRequest(input: ApprovalDecideInput): Record<string, unknown> {
  if (!Number.isSafeInteger(input.id) || input.id < 0) {
    throw new ApprovalRequestError('id must be a non-negative integer: queue ids are u64');
  }
  if (input.decision !== 'approve' && input.decision !== 'deny') {
    throw new ApprovalRequestError(
      `decision ${describe(input.decision)} is not a decision: the wire words are approve / deny`,
    );
  }
  if (!Number.isSafeInteger(input.at) || input.at < 0) {
    throw new ApprovalRequestError('at must be a non-negative integer tick');
  }

  const request: Record<string, unknown> = {
    id: input.id,
    decision: input.decision,
    at: input.at,
  };

  if (input.decision === 'deny') {
    const reason = input.reason ?? '';
    if (!(DENIAL_REASONS as readonly string[]).includes(reason)) {
      throw new ApprovalRequestError(
        `a denial needs one of the six reason words (${DENIAL_REASONS.join(', ')}), got ${describe(reason)}`,
      );
    }
    request['reason'] = reason;
  }

  return { request };
}

/** Production client: one `invoke`, one strict decode, and the two grant-safety cross-checks. */
export function createTauriApprovalClient(): ApprovalClient {
  return {
    async submit(input) {
      const payload = buildSubmitRequest(input);
      const raw = await invoke<unknown>(SUBMIT_APPROVAL_COMMAND, payload);
      const answer = parseApprovalDecision(raw);
      // The invariant, checked where it can still be refused: a submission joins the queue and
      // waits. An answer that says otherwise is not a queued request, and reporting it as one
      // would be the exact "queued looks like granted" defect this panel exists to prevent.
      if (answer.state !== 'pending') {
        throw new ApprovalDecodeError(
          `approval_submit answered state=${answer.state} for a new request: queueing never grants, so only pending is possible`,
        );
      }
      return answer;
    },

    async list(options) {
      const limit = requireLimit(options?.limit);
      const raw = await invoke<unknown>(LIST_APPROVALS_COMMAND, { limit });
      return parseApprovalBatch(raw);
    },

    async decide(input) {
      const payload = buildDecideRequest(input);
      const raw = await invoke<unknown>(DECIDE_APPROVAL_COMMAND, payload);
      const answer = parseApprovalDecision(raw);
      if (answer.id !== input.id) {
        throw new ApprovalDecodeError(
          `approval_decide answered for id ${String(answer.id)} but the request decided ${String(input.id)}: the reply belongs to another request`,
        );
      }
      const expected: ApprovalState = input.decision === 'approve' ? 'approved' : 'denied';
      if (answer.state !== expected) {
        // A denied decision must never be reported as allowed. Comparing the state to the
        // decision — rather than to "not pending" — is what makes an `approved` answer to a
        // `deny` loud instead of a row that reads as permission.
        throw new ApprovalDecodeError(
          `approval_decide was asked to ${input.decision} request ${String(input.id)} but answered state=${answer.state}: a decision may only produce its own outcome`,
        );
      }
      return answer;
    },
  };
}

/** Deterministic data for the stub client; in memory only, never a real queue. */
export interface StubApprovalData {
  readonly rows?: readonly ApprovalRequest[];
  /** Answers for `list`, in call order; the last one repeats. */
  readonly batches?: readonly ApprovalBatch[];
  /** Thrown instead of answering `list`. */
  readonly listError?: unknown;
  /** Thrown instead of answering `submit`. */
  readonly submitError?: unknown;
  /** Thrown instead of answering `decide`. */
  readonly decideError?: unknown;
  /**
   * The answer a successful submit produces.
   *
   * Never fabricated: a stub that invented `{ id: 1, state: 'pending' }` would let a panel test
   * pass against a shape the host never sends, so the caller supplies it — the same discipline
   * `createStubCardsClient` follows for its report.
   */
  readonly submitAnswer?: ApprovalDecision;
  /** The answer a successful decide produces; also never fabricated. */
  readonly decideAnswer?: ApprovalDecision;
}

/**
 * Test/dev-only client over in-memory rows.
 *
 * It applies the same request validation and the same two grant-safety cross-checks as the real
 * client, so a component test cannot pass by accepting an answer the production path would refuse.
 */
export function createStubApprovalClient(data: StubApprovalData = {}): ApprovalClient {
  let listCalls = 0;
  const rows = data.rows ?? [];

  const defaultBatch = (limit: number): ApprovalBatch => ({
    rows: rows.slice(0, limit),
    total: rows.length,
    pending: rows.filter((row) => row.state === 'pending').length,
    audit_total: rows.length,
    truncated: rows.length > limit,
  });

  return {
    async submit(input) {
      buildSubmitRequest(input);
      if (data.submitError !== undefined) {
        throw data.submitError;
      }
      const answer = data.submitAnswer;
      if (answer === undefined) {
        throw new ApprovalRequestError(
          'createStubApprovalClient: submit needs submitAnswer (or submitError) in its data',
        );
      }
      if (answer.state !== 'pending') {
        throw new ApprovalDecodeError(
          `approval_submit answered state=${answer.state} for a new request: queueing never grants, so only pending is possible`,
        );
      }
      return answer;
    },

    async list(options) {
      const limit = requireLimit(options?.limit);
      if (data.listError !== undefined) {
        throw data.listError;
      }
      const batches = data.batches;
      if (batches !== undefined && batches.length > 0) {
        const index = Math.min(listCalls, batches.length - 1);
        listCalls += 1;
        return parseApprovalBatch(batches[index]);
      }
      return defaultBatch(limit);
    },

    async decide(input) {
      buildDecideRequest(input);
      if (data.decideError !== undefined) {
        throw data.decideError;
      }
      const answer = data.decideAnswer;
      if (answer === undefined) {
        throw new ApprovalRequestError(
          'createStubApprovalClient: decide needs decideAnswer (or decideError) in its data',
        );
      }
      if (answer.id !== input.id) {
        throw new ApprovalDecodeError(
          `approval_decide answered for id ${String(answer.id)} but the request decided ${String(input.id)}: the reply belongs to another request`,
        );
      }
      const expected: ApprovalState = input.decision === 'approve' ? 'approved' : 'denied';
      if (answer.state !== expected) {
        throw new ApprovalDecodeError(
          `approval_decide was asked to ${input.decision} request ${String(input.id)} but answered state=${answer.state}: a decision may only produce its own outcome`,
        );
      }
      return answer;
    },
  };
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
