/**
 * Error mapping for the narrative panel (JOB-0025 §3.3).
 *
 * The command reuses the ten frozen `ErrorCode`s, so most failures already have
 * copy in `projection/errors.ts`. Two of them need more than the shared wording:
 *
 *   * `details.reason = "world-not-found"` — saying "投影请求参数无效，请检查
 *     view/cursor/limit" here would be a lie: nothing was wrong with the request,
 *     the world is gone.
 *   * `details.reason = "NARRATIVE_STORE_UNAVAILABLE"` — must never collapse into
 *     "this world has no prose". It is retryable, and the world is unaffected.
 *
 * The last group is the fallback: an unknown code still gets the shared catalog,
 * and a payload that is not an ApiError at all still gets a card with a code.
 */
import { ErrorCode } from '@worldcreation/contracts';
import { describe, expect, it } from 'vitest';

import { NarrativeDecodeError, NarrativeRequestError } from './client';
import { explainNarrativeError, readReason } from './errors';

/** The wire shape Tauri rejects with: a serialised `ApiError`. */
function apiError(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    code: 'INTERNAL',
    message: 'cannot open the narrative side channel: file is not a database',
    correlation_id: 'corr-narr-7',
    details: { reason: 'NARRATIVE_STORE_UNAVAILABLE' },
    ...overrides,
  };
}

describe('readReason', () => {
  it('reads details.reason from an object, a JSON string and an Error', () => {
    expect(readReason(apiError())).toBe('NARRATIVE_STORE_UNAVAILABLE');
    expect(readReason(JSON.stringify(apiError()))).toBe('NARRATIVE_STORE_UNAVAILABLE');
    expect(readReason(new Error(JSON.stringify(apiError())))).toBe('NARRATIVE_STORE_UNAVAILABLE');
  });

  it('returns null rather than throwing for anything unreadable', () => {
    expect(readReason(null)).toBeNull();
    expect(readReason('boom')).toBeNull();
    expect(readReason(new Error('boom'))).toBeNull();
    expect(readReason({ code: 'INTERNAL' })).toBeNull();
    expect(readReason({ code: 'INTERNAL', details: { reason: '  ' } })).toBeNull();
    expect(readReason({ code: 'INTERNAL', details: 'nope' })).toBeNull();
  });
});

describe('explainNarrativeError / the two reason-specific failures', () => {
  it('maps an unavailable side channel to a retryable card that says the world is fine', () => {
    const failure = explainNarrativeError(apiError());

    expect(failure.kind).toBe('retryable');
    expect(failure.retryable).toBe(true);
    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.title).toBe('模型嗓音（旁路存储）不可用');
    expect(failure.correlationId).toBe('corr-narr-7');
    // The distinction that matters: a broken store is not "no prose".
    expect(failure.explanation).toContain('不等于');
    expect(failure.explanation).toContain('世界状态');
  });

  it('maps an unknown world to a non-retryable WORLD_NOT_FOUND card', () => {
    const failure = explainNarrativeError(
      apiError({
        code: 'INVALID_ARGUMENT',
        message: 'unknown world_id "ab…": no save index at /data/worlds/ab…/index',
        details: { reason: 'world-not-found' },
      }),
    );

    expect(failure.kind).toBe('not_retryable');
    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.title).toContain('WORLD_NOT_FOUND');
    expect(failure.correlationId).toBe('corr-narr-7');
    // Not the generic INVALID_ARGUMENT copy about view/cursor/limit.
    expect(failure.explanation).not.toContain('cursor');
  });

  it('keeps the reason mapping when the rejection arrives as a JSON string', () => {
    const failure = explainNarrativeError(JSON.stringify(apiError()));
    expect(failure.title).toBe('模型嗓音（旁路存储）不可用');
    expect(failure.correlationId).toBe('corr-narr-7');
  });
});

describe('explainNarrativeError / client-side refusals', () => {
  it('maps a locally refused request without inventing a correlation id', () => {
    const failure = explainNarrativeError(new NarrativeRequestError('world id must not be blank'));
    expect(failure.kind).toBe('not_retryable');
    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.detail).toBe('world id must not be blank');
    expect(failure.correlationId).toBe('');
  });

  it('maps a decode failure to a non-retryable contract-mismatch card', () => {
    const failure = explainNarrativeError(new NarrativeDecodeError('narrative.total must be a number'));
    expect(failure.kind).toBe('not_retryable');
    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.title).toBe('叙事数据无法解析');
    expect(failure.detail).toContain('narrative.total');
  });
});

describe('explainNarrativeError / everything else keeps the shared catalog', () => {
  it('leaves a plain INTERNAL failure to the projection catalog', () => {
    const failure = explainNarrativeError({
      code: 'INTERNAL',
      message: 'the world workspace is unavailable',
      correlation_id: 'corr-9',
    });
    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.correlationId).toBe('corr-9');
    // Shared copy, not the store-specific one: no reason was given.
    expect(failure.title).not.toBe('模型嗓音（旁路存储）不可用');
  });

  it('treats BACKPRESSURE as backpressure rather than a generic error', () => {
    const failure = explainNarrativeError({ code: 'BACKPRESSURE', message: 'slow down', correlation_id: 'c1' });
    expect(failure.kind).toBe('backpressure');
  });

  it('still produces a card for a rejection that is not an ApiError at all', () => {
    const failure = explainNarrativeError(new Error('network died'));
    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.title.length).toBeGreaterThan(0);
    expect(failure.explanation.length).toBeGreaterThan(0);
  });
});