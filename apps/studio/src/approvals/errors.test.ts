/**
 * Reason-mapping tests for the approval panel.
 *
 * The point of this file is the distinction the task names as an invariant: an **unreadable**
 * store and an **empty** queue must never arrive at the same explanation. Every store failure is
 * pinned below to a failure that says the queue could not be read, and the empty case is pinned in
 * `ApprovalsPanel.test.tsx` where the two branches render side by side.
 */
import { describe, expect, it } from 'vitest';

import { ErrorCode } from '@worldcreation/contracts';

import { ApprovalDecodeError, ApprovalRequestError } from './client';
import {
  REASON_AGENT_STORE_INCONSISTENT,
  REASON_AGENT_STORE_UNAVAILABLE,
  REASON_QUEUE_FULL,
  REASON_QUEUE_NOT_FOUND,
  REASON_QUEUE_ALREADY_DECIDED,
  explainApprovalError,
  readApprovalReason,
} from './errors';

/** A rejection shaped exactly like the strings Tauri hands back. */
function rejection(code: ErrorCode, reason: string, correlation = 'corr-1'): string {
  return JSON.stringify({
    code,
    message: 'the agent store refused',
    details: { reason },
    correlation_id: correlation,
  });
}

describe('approval errors / store states are not empty states', () => {
  it('explains an unavailable agent store as "cannot read", and keeps the reason word', () => {
    const failure = explainApprovalError(
      rejection(ErrorCode.Internal, REASON_AGENT_STORE_UNAVAILABLE),
    );

    expect(failure.kind).toBe('retryable');
    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.reason).toBe(REASON_AGENT_STORE_UNAVAILABLE);
    expect(failure.correlationId).toBe('corr-1');
    expect(failure.title).toContain(REASON_AGENT_STORE_UNAVAILABLE);
    // The sentence that carries the whole point: unknown is not the same as none.
    expect(failure.explanation).toContain('读不出来');
    expect(failure.explanation).toContain('不是“没有待裁决的请求”');
  });

  it('explains an inconsistent store as data corruption that retrying cannot fix', () => {
    const failure = explainApprovalError(
      rejection(ErrorCode.Internal, REASON_AGENT_STORE_INCONSISTENT),
    );

    expect(failure.kind).toBe('not_retryable');
    expect(failure.retryable).toBe(false);
    expect(failure.reason).toBe(REASON_AGENT_STORE_INCONSISTENT);
    expect(failure.title).toContain(REASON_AGENT_STORE_INCONSISTENT);
    expect(failure.recovery).toContain('备份');
  });

  it('explains an unknown queue id as recoverable, and says nothing was decided', () => {
    const failure = explainApprovalError(rejection(ErrorCode.InvalidArgument, REASON_QUEUE_NOT_FOUND));

    expect(failure.kind).toBe('retryable');
    expect(failure.retryable).toBe(true);
    expect(failure.reason).toBe(REASON_QUEUE_NOT_FOUND);
    expect(failure.explanation).toContain('没有记录被批准');
    expect(failure.explanation).toContain('也没有记录被拒绝');
  });

  it('presents a full queue as backpressure rather than as a malformed request', () => {
    const failure = explainApprovalError(rejection(ErrorCode.Backpressure, REASON_QUEUE_FULL));

    expect(failure.kind).toBe('backpressure');
    expect(failure.code).toBe(ErrorCode.Backpressure);
    expect(failure.retryable).toBe(true);
    expect(failure.explanation).toContain('容量保护');
  });
});

describe('approval errors / reason words and fallbacks', () => {
  it('uses the label table for a queue reason and keeps the wire word in the title', () => {
    const failure = explainApprovalError(
      rejection(ErrorCode.InvalidArgument, REASON_QUEUE_ALREADY_DECIDED),
    );

    expect(failure.reason).toBe(REASON_QUEUE_ALREADY_DECIDED);
    expect(failure.title).toContain(REASON_QUEUE_ALREADY_DECIDED);
    expect(failure.retryable).toBe(false);
    expect(failure.explanation.length).toBeGreaterThan(0);
  });

  it('reads the reason out of an Error whose message is the JSON rejection', () => {
    const failure = explainApprovalError(
      new Error(rejection(ErrorCode.Internal, REASON_AGENT_STORE_UNAVAILABLE)),
    );

    expect(failure.reason).toBe(REASON_AGENT_STORE_UNAVAILABLE);
    expect(readApprovalReason(new Error(rejection(ErrorCode.Internal, 'weird-word')))).toBe(
      'weird-word',
    );
  });

  it('falls back to the shared catalog when there is no reason at all, and reports reason null', () => {
    const failure = explainApprovalError(
      rejection(ErrorCode.InvalidArgument, '' /* reason omitted below */),
    );

    expect(failure.reason).toBeNull();
    // The catalog's own INVALID_ARGUMENT entry, not an invented one.
    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.title).toContain('INVALID_ARGUMENT');
  });

  it('blames the request, not the host, when the client refused locally', () => {
    const failure = explainApprovalError(new ApprovalRequestError('the approval window is empty'));

    expect(failure.code).toBe(ErrorCode.InvalidArgument);
    expect(failure.kind).toBe('not_retryable');
    expect(failure.detail).toContain('window is empty');
    expect(failure.reason).toBeNull();
  });

  it('explains a decode failure as a contract problem, never as an empty queue', () => {
    const failure = explainApprovalError(new ApprovalDecodeError('truncated disagrees with rows'));

    expect(failure.code).toBe(ErrorCode.Internal);
    expect(failure.kind).toBe('not_retryable');
    expect(failure.detail).toContain('truncated disagrees');
  });
});
