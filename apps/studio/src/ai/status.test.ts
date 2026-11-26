/**
 * The `AiStatus` decoder is the only place the UI trusts the sidecar's wire shape
 * (JOB-0005 §4.6). These tests pin two things at once:
 *
 * 1. The five decode rules — u64 counters stay decimal strings, u32 counts are
 *    bounded integers, the three `Option`s are present-and-null rather than
 *    omitted, `mode` is one of the frozen five, and an unknown extra key is
 *    tolerated (the sidecar may grow fields additively).
 * 2. The exact field set, sorted, against the §4.6 table. That is also the guard
 *    for the hand-written interface in `ai/status.ts`: when `m3-app-ai` lands and
 *    `AiStatusDto` is generated into `packages/contracts`, swapping the interface
 *    for a re-export must not change what this test sees.
 *
 * A bad shape must raise `AiDecodeError`, never produce `undefined` that later
 * renders as a blank field.
 */
import { describe, expect, it } from 'vitest';

import { AiDecodeError, isModelUnavailable, modeLabel, parseAiStatus } from './status';

/** A complete, contract-shaped payload. Tests override exactly one field. */
const VALID = {
  enabled: true,
  mode: 'ready',
  queued: 3,
  in_flight: 1,
  proposals_accepted: '9007199254740993',
  proposals_rejected: '2',
  proposals_expired: '0',
  requests_dropped: '7',
  last_error: null,
  model_id: 'qwen2.5-7b-instruct',
  last_latency_ms: 412,
};

function withField(key: string, value: unknown): Record<string, unknown> {
  return { ...VALID, [key]: value };
}

function withoutField(key: string): Record<string, unknown> {
  const copy: Record<string, unknown> = { ...VALID };
  delete copy[key];
  return copy;
}

describe('parseAiStatus / frozen §4.6 shape', () => {
  it('decodes the wire payload verbatim, keeping u64 counters as decimal strings', () => {
    const status = parseAiStatus(VALID);

    expect(status).toEqual({
      enabled: true,
      mode: 'ready',
      queued: 3,
      in_flight: 1,
      proposals_accepted: '9007199254740993',
      proposals_rejected: '2',
      proposals_expired: '0',
      requests_dropped: '7',
      last_error: null,
      model_id: 'qwen2.5-7b-instruct',
      last_latency_ms: 412,
    });
    // 2^53 + 1 would already be wrong as a number; it must survive as text.
    expect(status.proposals_accepted).toBe('9007199254740993');
    expect(typeof status.proposals_accepted).toBe('string');
  });

  it('decodes exactly the eleven §4.6 fields and nothing else', () => {
    expect(Object.keys(parseAiStatus(VALID)).sort()).toEqual(
      [
        'enabled',
        'in_flight',
        'last_error',
        'last_latency_ms',
        'mode',
        'model_id',
        'proposals_accepted',
        'proposals_expired',
        'proposals_rejected',
        'queued',
        'requests_dropped',
      ].sort(),
    );
  });

  it('tolerates an additive extra field instead of rejecting the status', () => {
    const status = parseAiStatus({ ...VALID, future_field: { nested: true } });

    expect(status.mode).toBe('ready');
    expect('future_field' in status).toBe(false);
  });

  it('rejects a u64 counter sent as a JSON number instead of a decimal string', () => {
    expect(() => parseAiStatus(withField('proposals_accepted', 5))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_accepted', 5))).toThrow(
      /proposals_accepted must be a u64 decimal string/,
    );
    // Same rule for every u64 field, including the dropped-request counter.
    expect(() => parseAiStatus(withField('requests_dropped', 0))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_expired', '1.5'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('proposals_rejected', '-1'))).toThrow(AiDecodeError);
  });

  it('rejects a missing required field rather than returning undefined', () => {
    expect(() => parseAiStatus(withoutField('queued'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withoutField('proposals_rejected'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withoutField('enabled'))).toThrow(AiDecodeError);
  });

  it('rejects an omitted Option: null is a value, a missing key is a contract mismatch', () => {
    expect(() => parseAiStatus(withoutField('model_id'))).toThrow(/must be present and null/);
    expect(() => parseAiStatus(withoutField('last_error'))).toThrow(/must be present and null/);
    expect(() => parseAiStatus(withoutField('last_latency_ms'))).toThrow(
      /must be present and null/,
    );
  });

  it('rejects a mode outside the five frozen strings', () => {
    expect(() => parseAiStatus(withField('mode', 'offline'))).toThrow(
      /mode must be one of disabled \| no_model \| ready \| degraded \| failing/,
    );
    expect(() => parseAiStatus(withField('mode', ''))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('mode', 3))).toThrow(AiDecodeError);
  });

  it('rejects u32 counts that are negative, fractional, or past the u32 ceiling', () => {
    expect(() => parseAiStatus(withField('queued', -1))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('queued', 1.5))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('in_flight', 4_294_967_296))).toThrow(/u32/);
    expect(() => parseAiStatus(withField('in_flight', '2'))).toThrow(/u32/);
    // The ceiling itself is legitimate.
    expect(parseAiStatus(withField('in_flight', 4_294_967_295)).in_flight).toBe(4_294_967_295);
  });

  it('rejects malformed optional values instead of coercing them', () => {
    expect(() => parseAiStatus(withField('last_latency_ms', '412'))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('last_latency_ms', -5))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('model_id', 42))).toThrow(AiDecodeError);
    expect(() => parseAiStatus(withField('enabled', 'true'))).toThrow(AiDecodeError);
    expect(parseAiStatus(withField('model_id', null)).model_id).toBeNull();
  });

  it('rejects non-object payloads (null, array, string, undefined)', () => {
    expect(() => parseAiStatus(null)).toThrow(/must be an object/);
    expect(() => parseAiStatus([])).toThrow(/must be an object/);
    expect(() => parseAiStatus('ok')).toThrow(/must be an object/);
    expect(() => parseAiStatus(undefined)).toThrow(/must be an object/);
  });
});

describe('AI mode helpers', () => {
  it('treats only no_model / degraded / failing as "model unavailable"', () => {
    expect(isModelUnavailable('no_model')).toBe(true);
    expect(isModelUnavailable('degraded')).toBe(true);
    expect(isModelUnavailable('failing')).toBe(true);
    // Switched off by the user is not a model failure, and ready is ready.
    expect(isModelUnavailable('disabled')).toBe(false);
    expect(isModelUnavailable('ready')).toBe(false);
  });

  it('labels every mode with distinct, non-empty copy', () => {
    const labels = (['disabled', 'no_model', 'ready', 'degraded', 'failing'] as const).map(
      (mode) => modeLabel(mode),
    );

    expect(labels.every((label) => label.length > 0)).toBe(true);
    expect(new Set(labels).size).toBe(labels.length);
    expect(modeLabel('degraded')).toContain('降级');
  });
});