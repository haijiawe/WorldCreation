/**
 * Explanation tests for advance rejections.
 *
 * The point of this file is that every rejection shape the host can produce ends in a different,
 * truthful sentence — and that the two `reason` words get their own copy, because the shared
 * catalog has no entry for "you asked for more ticks than one call accepts" and would otherwise
 * describe it as a generic invalid argument.
 *
 * `explainProjectionError` is the fallback for the unreasoned `INTERNAL` answers (a tick failed to
 * apply, or the save that would keep the ticks failed). Those must not be softened: the world in
 * memory moved even when the disk did not.
 */
import { describe, expect, it } from 'vitest';

import { ErrorCode } from '@worldcreation/contracts';

import {
  AdvanceDecodeError,
  AdvanceRequestError,
  REASON_ADVANCE_NOTHING_TO_DO,
  REASON_ADVANCE_TOO_MANY_TICKS,
} from './client';
import {
  explainAdvanceError,
  readAdvanceLimit,
  readAdvanceReason,
} from './errors';

/** The shape `tauri::command` actually rejects with: a JSON object encoded into a string. */
function wireError(payload: Record<string, unknown>): string {
  return JSON.stringify(payload);
}

describe('advance errors / the local rejections', () => {
  it('explains a request it refused to send as a local invalid argument', () => {
    const failure = explainAdvanceError(
      new AdvanceRequestError('advance_world needs a whole tick count in 1..=1000, got 0'),
    );

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.reason).toBeNull();
    // The decisive claim: nothing was advanced, because nothing was sent.
    expect(failure.explanation).toContain('世界没有被推进');
  });

  it('explains an undecodable report as a contract bug, not a user condition', () => {
    const failure = explainAdvanceError(
      new AdvanceDecodeError('advance_world reports to_tick (99) below from_tick (100)'),
    );

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.retryable).toBe(false);
    expect(failure.reason).toBeNull();
  });
});

describe('advance errors / the two reasons the host attaches', () => {
  it('quotes the host limit when the request asked for too many ticks', () => {
    const failure = explainAdvanceError(
      wireError({
        code: 'INVALID_ARGUMENT',
        message: 'advance_world accepts at most 1000 ticks per call, but 5000 were requested',
        correlation_id: 'corr-1',
        details: { reason: REASON_ADVANCE_TOO_MANY_TICKS, max_ticks: 1000, requested_ticks: 5000 },
      }),
    );

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.reason).toBe(REASON_ADVANCE_TOO_MANY_TICKS);
    expect(failure.correlationId).toBe('corr-1');
    expect(failure.explanation).toContain('5000');
    expect(failure.explanation).toContain('1000');
    // The reassurance a user needs after a refusal: the world did not move.
    expect(failure.explanation).toContain('世界没有被推进');
    expect(failure.recovery).toContain('分几次');
  });

  it('explains a zero-tick request as refused rather than as a no-op success', () => {
    const failure = explainAdvanceError(
      wireError({
        code: 'INVALID_ARGUMENT',
        message: 'advance_world needs at least one tick',
        correlation_id: 'corr-2',
        details: { reason: REASON_ADVANCE_NOTHING_TO_DO },
      }),
    );

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.reason).toBe(REASON_ADVANCE_NOTHING_TO_DO);
    expect(failure.explanation).toContain('快照');
  });

  it('falls back to the shared catalog for an invalid argument with no reason', () => {
    const failure = explainAdvanceError(
      wireError({
        code: 'INVALID_ARGUMENT',
        message: 'no world is open and the request named none',
        correlation_id: 'corr-3',
      }),
    );

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.reason).toBeNull();
    // The host's message survives the fallback: it is the only clue for an unreasoned answer.
    expect(failure.detail).toContain('no world is open');
    expect(failure.correlationId).toBe('corr-3');
  });

  it('keeps the host message on an INTERNAL save failure instead of the generic copy', () => {
    const failure = explainAdvanceError(
      wireError({
        code: 'INTERNAL',
        message:
          'the world advanced to tick 61 but the save that would make that durable failed: disk full',
        correlation_id: 'corr-4',
      }),
    );

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.reason).toBeNull();
    expect(failure.detail).toContain('but the save that would make that durable failed');
  });
});

describe('advance errors / reading the reason out of any rejection shape', () => {
  it('reads the reason from a string, an Error wrapping a string, and a decoded object', () => {
    const payload = {
      code: 'INVALID_ARGUMENT',
      details: { reason: REASON_ADVANCE_TOO_MANY_TICKS },
    };

    expect(readAdvanceReason(wireError(payload))).toBe(REASON_ADVANCE_TOO_MANY_TICKS);
    expect(readAdvanceReason(new Error(wireError(payload)))).toBe(REASON_ADVANCE_TOO_MANY_TICKS);
    expect(readAdvanceReason(payload)).toBe(REASON_ADVANCE_TOO_MANY_TICKS);
  });

  it('reads no reason from a payload that has none', () => {
    expect(readAdvanceReason(wireError({ code: 'INTERNAL', message: 'boom' }))).toBeNull();
    expect(readAdvanceReason('not json at all')).toBeNull();
    expect(readAdvanceReason(undefined)).toBeNull();
  });

  it('reads the limit only when it is a positive safe integer', () => {
    expect(readAdvanceLimit({ details: { max_ticks: 1000 } })).toBe(1000);
    expect(readAdvanceLimit({ details: { max_ticks: 0 } })).toBeNull();
    expect(readAdvanceLimit({ details: { max_ticks: '1000' } })).toBeNull();
    expect(readAdvanceLimit({})).toBeNull();
  });
});
