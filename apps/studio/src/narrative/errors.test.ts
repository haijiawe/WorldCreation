/**
 * 叙事面板的错误映射（JOB-0025 §3.3）。
 *
 * 该命令复用十个冻结的 `ErrorCode`，所以大多数失败在
 * `projection/errors.ts` 里已经有文案了。其中两个需要的比共享措辞更多：
 *
 *   * `details.reason = "world-not-found"` — saying "投影请求参数无效，请检查
 *     “view/cursor/limit” 在这里会是一句谎话：请求本身没有任何问题，
 *     是世界没了。
 *   `details.reason = "NARRATIVE_STORE_UNAVAILABLE"` —— 绝不能塌缩成
 *     “这个世界没有散文”。它是可重试的，世界不受影响。
 *
 * 最后一组是兜底：未知的错误码仍然拿到共享目录，
 * 而压根不是 ApiError 的 payload 也仍然得到一张带错误码的卡片。
 */
import { ErrorCode } from '@worldcreation/contracts';
import { describe, expect, it } from 'vitest';

import { NarrativeDecodeError, NarrativeRequestError } from './client';
import { explainNarrativeError, readReason } from './errors';

/** Tauri 拒绝时给出的传输形态：序列化后的 `ApiError`。 */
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
    // 要紧的区别：store 坏了不等于“没有散文”。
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
    // 不是关于 view/cursor/limit 的通用 INVALID_ARGUMENT 文案。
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
    // 共享文案，而不是那个 store 专用的：没有给出原因。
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