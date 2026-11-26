/**
 * The wire-code → Chinese-copy mapping is the page's only source of failure
 * text, so these tests pin the retry policy (retryable vs not, stale vs
 * backpressure) instead of asserting full sentences.
 */
import { describe, expect, it } from 'vitest';

import { ProjectionDecodeError, ProjectionRequestError } from './client';
import { explainProjectionError } from './errors';

describe('explainProjectionError', () => {
  it('treats STALE_REVISION as a refresh prompt, not a dead end', () => {
    const failure = explainProjectionError({
      code: 'STALE_REVISION',
      message: 'cursor revision 5 is behind 9',
      correlation_id: 'corr-stale',
    });

    expect(failure.kind).toBe('stale');
    expect(failure.retryable).toBe(true);
    expect(failure.code).toBe('STALE_REVISION');
    expect(failure.recovery).toContain('刷新');
    expect(failure.correlationId).toBe('corr-stale');
  });

  it('keeps BACKPRESSURE a load-protection signal with a backoff hint', () => {
    const failure = explainProjectionError({
      code: 'BACKPRESSURE',
      message: 'tick budget exceeded',
      correlation_id: 'corr-bp',
    });

    expect(failure.kind).toBe('backpressure');
    expect(failure.retryable).toBe(true);
    expect(failure.explanation).toContain('负载保护');
    expect(failure.recovery).toContain('退避');
    expect(failure.title).not.toContain('失败');
  });

  it('marks PROJECTION_PAYLOAD_TOO_LARGE as not retryable and names the 256 KB cap', () => {
    const failure = explainProjectionError({
      code: 'PROJECTION_PAYLOAD_TOO_LARGE',
      message: 'page 384 KiB',
      correlation_id: 'corr-big',
    });

    expect(failure.kind).toBe('not_retryable');
    expect(failure.retryable).toBe(false);
    expect(failure.explanation).toContain('256 KB');
    expect(failure.recovery).toContain('分页');
  });

  it('reports an unparseable projection body as a contract mismatch', () => {
    const failure = explainProjectionError(new ProjectionDecodeError('world_overview.rows must be an array'));

    expect(failure.kind).toBe('not_retryable');
    expect(failure.retryable).toBe(false);
    expect(failure.title).toContain('无法解析');
    expect(failure.detail).toContain('world_overview.rows');
  });

  it('reports a request the client refused for a missing world_id as INVALID_ARGUMENT', () => {
    const failure = explainProjectionError(
      new ProjectionRequestError('projection_query called without world_id'),
    );

    // Contract §5.3 item 1: a missing world_id is INVALID_ARGUMENT, and a
    // caller bug is not retryable with the same request.
    expect(failure.code).toBe('INVALID_ARGUMENT');
    expect(failure.kind).toBe('not_retryable');
    expect(failure.retryable).toBe(false);
    expect(failure.title).toContain('world_id');
    expect(failure.recovery).toContain('世界选择器');
    expect(failure.detail).toContain('without world_id');
  });

  it('normalizes an unknown rejection to the retryable INTERNAL copy', () => {
    const failure = explainProjectionError('not a wire error at all');

    expect(failure.code).toBe('INTERNAL');
    expect(failure.kind).toBe('retryable');
    expect(failure.retryable).toBe(true);
    expect(failure.explanation).not.toBe('');
  });
});