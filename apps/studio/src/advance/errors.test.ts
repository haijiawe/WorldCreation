/**
 * advance 拒绝场景的解释文案测试。
 *
 * 本文件的重点在于：宿主可能产生的每一种拒绝形态，都落到一句各不相同、
 * 且如实的句子里——两个 `reason` 词各有自己的文案，因为共享的
 * 文案目录里没有「你要求的 tick 数超过单次调用上限」这一条，否则会把它
 * 描述成一条笼统的无效参数。
 *
 * `explainProjectionError` 是没有给出原因的 `INTERNAL` 应答的兜底（某个 tick 未能
 * 应用，或本应保住这些 tick 的存盘失败了）。这些不能说得含糊：内存中的世界
 * 已经推进，即便磁盘没有。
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

/** `tauri::command` 实际拒绝时给出的形态：一个被编码进字符串的 JSON 对象。 */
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
    // 关键断言：什么都没有推进，因为什么都没有发出。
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
    // 被拒绝后用户需要的定心丸：世界没有推进。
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
    // 宿主的消息在兜底之后仍然保留：对没有给出原因的应答来说，那是唯一的线索。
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
