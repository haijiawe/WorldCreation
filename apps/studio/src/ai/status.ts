/**
 * The AI sidecar status value object, decoded strictly (JOB-0005 §4.6/§4.7).
 *
 * PROVENANCE — read this before editing the type below.
 *
 * `AiStatus` is the *generated* wire DTO (`app_api::AiStatusDto`, §4.7.1), exported
 * through `packages/contracts` by `just generate`, plus exactly one narrowing: the wire
 * carries `mode` as a plain `string` — deliberately, so a sidecar that grows a sixth
 * mode is still decodable as a status — and this app narrows it to the closed `AiMode`
 * union only after `parseAiStatus` has checked it against `AI_MODES`. Every other field
 * is the generated type verbatim, so `just check-generated` is the authority on the
 * shape and this file cannot drift from the Rust DTO again.
 *
 * Decoding rules (each one pinned by `status.test.ts`):
 *
 * - `enabled` is a boolean; `mode` is one of the five frozen strings. An unknown
 *   mode is REJECTED rather than displayed as a raw string: the badge and the
 *   degraded banner key off it, so an unrecognized mode would silently render
 *   the wrong health.
 * - `queued` / `in_flight` are u32: numbers, integers, 0..=4294967295. A
 *   negative or fractional value is a contract mismatch.
 * - The three proposal counters plus `requests_dropped` are u64 and MUST arrive
 *   as decimal strings (§5.3.1 item 1). A JSON number is rejected instead of
 *   being coerced, exactly like `projection/client.ts`: above 2^53 the precision
 *   is already gone, and stringifying it would launder a corrupt status.
 * - `last_error`, `model_id`, `last_latency_ms` are plain `Option`s, so they are
 *   always PRESENT and `null` when empty. A missing key is a contract mismatch,
 *   not something to guess at. `last_latency_ms` is the one `u64` that crosses as
 *   a JSON NUMBER (§4.7.1): it is a millisecond reading far below 2^53, and the
 *   UI formats it, so a decimal string is rejected there.
 * - Unknown extra keys are tolerated: the sidecar may grow fields, and rejecting
 *   them would make the panel break on a strictly additive backend change.
 */
import type { AiStatusDto } from '@worldcreation/contracts';

import { AI_MODE_LABELS, AI_MODES, type AiMode } from './modes';

/**
 * The decoded AI status: the generated §4.7.1 DTO with `mode` narrowed.
 *
 * `Omit` rather than a hand-written interface because the eleven fields are frozen in
 * `crates/app-api/src/ai.rs`; if one is renamed there, this type changes with it and the
 * panels stop compiling instead of reading `undefined` at runtime.
 */
export type AiStatus = Omit<AiStatusDto, 'mode'> & {
  /** Always one of `AI_MODES`; anything else was rejected by `parseAiStatus`. */
  readonly mode: AiMode;
};

/**
 * An AI status payload did not match the frozen DTO.
 *
 * Distinct from a transport `ApiError`: retrying the same call cannot fix a
 * schema mismatch, so `ai/errors.ts` maps this to a not-retryable failure with
 * its own explanation.
 */
export class AiDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AiDecodeError';
  }
}

/** The largest value a u32 wire field may carry. */
const U32_MAX = 4_294_967_295;

/**
 * Decodes one `ai_status` / `set_ai_enabled` payload.
 *
 * Both commands return the same DTO (§4.6), so both go through this function —
 * the toggle cannot end up trusting a looser decoder than the initial read.
 */
export function parseAiStatus(value: unknown): AiStatus {
  const record = requireRecord(value, 'ai_status');

  const mode = readString(record, 'mode', 'ai_status');
  if (!isAiMode(mode)) {
    throw new AiDecodeError(
      `ai_status.mode must be one of ${AI_MODES.join(' | ')}, got ${describe(mode)} (${String(mode)})`,
    );
  }

  return {
    enabled: readBoolean(record, 'enabled', 'ai_status'),
    mode,
    queued: readU32(record, 'queued', 'ai_status'),
    in_flight: readU32(record, 'in_flight', 'ai_status'),
    proposals_accepted: readU64Text(record, 'proposals_accepted', 'ai_status'),
    proposals_rejected: readU64Text(record, 'proposals_rejected', 'ai_status'),
    proposals_expired: readU64Text(record, 'proposals_expired', 'ai_status'),
    requests_dropped: readU64Text(record, 'requests_dropped', 'ai_status'),
    last_error: readNullableString(record, 'last_error', 'ai_status'),
    model_id: readNullableString(record, 'model_id', 'ai_status'),
    last_latency_ms: readNullableU32(record, 'last_latency_ms', 'ai_status'),
  };
}

/** Runtime guard for the five frozen mode strings. */
export function isAiMode(value: unknown): value is AiMode {
  return typeof value === 'string' && (AI_MODES as readonly string[]).includes(value);
}

/**
 * Whether the AI side cannot serve proposals right now.
 *
 * `disabled` is not "unavailable" — that is the user switching AI off — and
 * `ready` is of course available. The other three mean the model is missing,
 * degraded (fallback) or repeatedly failing; the panel shows the explicit
 * "AI 不可用，世界仍在推进" banner for them, on top of the ready state, without
 * turning them into a sixth state (contract §4.7).
 */
export function isModelUnavailable(mode: AiMode): boolean {
  return mode === 'no_model' || mode === 'degraded' || mode === 'failing';
}

/** Human label for a mode badge; exhaustive so a new mode is a typecheck error. */
export function modeLabel(mode: AiMode): string {
  return AI_MODE_LABELS[mode];
}

function readU64Text(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new AiDecodeError(`${path}.${key} must be a u64 decimal string, got ${describe(raw)}`);
  }
  return raw;
}

function readU32(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0 || raw > U32_MAX) {
    throw new AiDecodeError(
      `${path}.${key} must be a u32 integer in 0..=${U32_MAX}, got ${describe(raw)} (${String(raw)})`,
    );
  }
  return raw;
}

function readNullableU32(record: Record<string, unknown>, key: string, path: string): number | null {
  if (!(key in record)) {
    throw new AiDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 item 5)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0 || raw > U32_MAX) {
    throw new AiDecodeError(
      `${path}.${key} must be null or a u32 integer in 0..=${U32_MAX}, got ${describe(raw)} (${String(raw)})`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new AiDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new AiDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §5.3 item 5)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string') {
    throw new AiDecodeError(`${path}.${key} must be a string or null, got ${describe(raw)}`);
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new AiDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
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
    throw new AiDecodeError(`${what} must be an object, got ${describe(value)}`);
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