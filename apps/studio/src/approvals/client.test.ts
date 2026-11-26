/**
 * Transport tests for the approval queue client.
 *
 * These pin the three things that make the panel honest before any pixel is drawn:
 *
 *   * the argument shapes travel snake_case under `request`, because the host declares
 *     `rename_all = "snake_case"` and a camel-case key arrives as a missing field;
 *   * `approval_submit` may only answer `pending` — queueing never grants;
 *   * `approval_decide` may only answer the state its own decision implies — a denial answered
 *     with `approved` is a lie the client refuses instead of rendering.
 *
 * Everything is asserted against `invoke` itself, so a request the page would never have sent
 * cannot pass by being "reasonable".
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  ApprovalDecodeError,
  ApprovalRequestError,
  DECIDE_APPROVAL_COMMAND,
  DEFAULT_APPROVAL_LIMIT,
  LIST_APPROVALS_COMMAND,
  MAX_APPROVAL_LIMIT,
  SUBMIT_APPROVAL_COMMAND,
  createTauriApprovalClient,
  noteByteLength,
} from './client';
import { approvedRow, batch, decision, emptyBatch, pendingRow } from './fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

/** The client under test; one per test, because `invoke` is the only state it holds. */
function client() {
  return createTauriApprovalClient();
}

describe('approval client / submit', () => {
  it('sends the request snake_case under `request` and accepts a pending answer', async () => {
    invokeMock.mockResolvedValue(decision({ id: 11, pending: 1, audit_total: 1 }));

    const answer = await client().submit({
      tool: 'spawn_entity',
      scope: 'repeating',
      grantedAt: 4,
      expiresAt: 40,
      note: '把一只鹿放进森林',
    });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith(SUBMIT_APPROVAL_COMMAND, {
      request: {
        tool: 'spawn_entity',
        granted_at: 4,
        expires_at: 40,
        scope: 'repeating',
        note: '把一只鹿放进森林',
      },
    });
    expect(answer.state).toBe('pending');
    expect(answer.id).toBe(11);
  });

  it('refuses an answer that is not pending: queueing never grants', async () => {
    invokeMock.mockResolvedValue(decision({ state: 'approved', id: 11 }));

    await expect(
      client().submit({
        tool: 'echo',
        scope: 'one_shot',
        grantedAt: 0,
        expiresAt: 100,
        note: '',
      }),
    ).rejects.toBeInstanceOf(ApprovalDecodeError);
    // The failure names the invariant, so a log line is enough to see what happened.
    await expect(
      client().submit({
        tool: 'echo',
        scope: 'one_shot',
        grantedAt: 0,
        expiresAt: 100,
        note: '',
      }),
    ).rejects.toThrow(/queueing never grants/);
  });

  it('refuses an empty window locally, before anything reaches the host', async () => {
    await expect(
      client().submit({
        tool: 'echo',
        scope: 'one_shot',
        grantedAt: 100,
        expiresAt: 100,
        note: '',
      }),
    ).rejects.toBeInstanceOf(ApprovalRequestError);
    // Not merely "did not succeed": the host was never asked.
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('counts the note limit in UTF-8 bytes, not characters', async () => {
    // 170 Chinese characters are 510 bytes and fit; 171 are 513 and do not.
    expect(noteByteLength('世'.repeat(170))).toBe(510);
    invokeMock.mockResolvedValue(decision());

    await expect(
      client().submit({
        tool: 'echo',
        scope: 'one_shot',
        grantedAt: 0,
        expiresAt: 100,
        note: '世'.repeat(171),
      }),
    ).rejects.toThrow(/513 bytes and the limit is 512/);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('approval client / list', () => {
  it('sends an explicit limit and defaults to a sane one when none is given', async () => {
    invokeMock.mockResolvedValue({ ...emptyBatch(), audit_total: 0 });

    await client().list({ limit: 200 });
    expect(invokeMock).toHaveBeenLastCalledWith(LIST_APPROVALS_COMMAND, { limit: 200 });

    await client().list();
    expect(invokeMock).toHaveBeenLastCalledWith(LIST_APPROVALS_COMMAND, {
      limit: DEFAULT_APPROVAL_LIMIT,
    });
  });

  it('clamps a limit above the host ceiling instead of sending a number it would rewrite', async () => {
    invokeMock.mockResolvedValue(emptyBatch());

    await client().list({ limit: MAX_APPROVAL_LIMIT + 5000 });

    expect(invokeMock).toHaveBeenCalledWith(LIST_APPROVALS_COMMAND, { limit: MAX_APPROVAL_LIMIT });
  });

  it('refuses limit 0: the host would read it as "use the default" and hide what was asked', async () => {
    await expect(client().list({ limit: 0 })).rejects.toBeInstanceOf(ApprovalRequestError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a batch whose truncation flag contradicts its own rows', async () => {
    // One row of a total of nine, but `truncated: false` — the page would have said "that is all".
    invokeMock.mockResolvedValue(
      batch({ rows: [pendingRow()], total: 9, pending: 1, truncated: false }),
    );

    await expect(client().list({ limit: 50 })).rejects.toThrow(/truncated/);
  });

  it('refuses a batch that claims more rows than its own total', async () => {
    invokeMock.mockResolvedValue(
      batch({ rows: [pendingRow(), approvedRow()], total: 1, pending: 1, truncated: false }),
    );

    await expect(client().list({ limit: 50 })).rejects.toBeInstanceOf(ApprovalDecodeError);
  });
});

describe('approval client / decide', () => {
  it('omits reason for an approval and sends it for a denial', async () => {
    invokeMock.mockResolvedValue(decision({ state: 'approved', id: 5 }));

    await client().decide({ id: 5, decision: 'approve', at: 12 });
    expect(invokeMock).toHaveBeenLastCalledWith(DECIDE_APPROVAL_COMMAND, {
      request: { id: 5, decision: 'approve', at: 12 },
    });

    invokeMock.mockResolvedValue(
      decision({ state: 'denied', id: 6, denial: 'approval_policy_forbidden' }),
    );
    await client().decide({
      id: 6,
      decision: 'deny',
      at: 13,
      reason: 'approval_policy_forbidden',
    });
    expect(invokeMock).toHaveBeenLastCalledWith(DECIDE_APPROVAL_COMMAND, {
      request: {
        id: 6,
        decision: 'deny',
        at: 13,
        reason: 'approval_policy_forbidden',
      },
    });
  });

  it('refuses an `approved` answer to a denial: a denied request is never reported as allowed', async () => {
    invokeMock.mockResolvedValue(decision({ state: 'approved', id: 5 }));

    await expect(
      client().decide({ id: 5, decision: 'deny', at: 12, reason: 'approval_risk_too_high' }),
    ).rejects.toThrow(/a decision may only produce its own outcome/);
  });

  it('refuses an answer about a different request', async () => {
    invokeMock.mockResolvedValue(decision({ state: 'approved', id: 99 }));

    await expect(client().decide({ id: 5, decision: 'approve', at: 12 })).rejects.toThrow(
      /belongs to another request/,
    );
  });

  it('refuses a denial without one of the six reason words, before invoking', async () => {
    await expect(client().decide({ id: 5, decision: 'deny', at: 12 })).rejects.toBeInstanceOf(
      ApprovalRequestError,
    );
    await expect(
      client().decide({ id: 5, decision: 'deny', at: 12, reason: 'because' }),
    ).rejects.toThrow(/one of the six reason words/);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
