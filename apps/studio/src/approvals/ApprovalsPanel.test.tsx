/**
 * Panel tests for the approval queue.
 *
 * The two families worth reading first:
 *
 *   * `empty is not unreadable` — the same screen must tell "there is nothing waiting" and "the
 *     queue could not be read" differently. A panel that showed an empty list for a broken store
 *     would pass a happy-path test and still be the defect this whole job exists to remove.
 *   * `queued is not granted` — a pending row must not render like permission, and a denial must
 *     never produce the "already approved" sentence.
 *
 * The double records every call, so each test also pins what would have crossed the IPC boundary.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi, type Mock } from 'vitest';

import type { ApprovalBatch, ApprovalClient, ApprovalDecision } from './client';
import { ApprovalsPanel } from './ApprovalsPanel';
import {
  approvedRow,
  batch,
  decision,
  deniedRow,
  emptyBatch,
  expiredRow,
  pendingRow,
} from './fixtures';

interface Double {
  readonly client: ApprovalClient;
  readonly list: Mock<ApprovalClient['list']>;
  readonly submit: Mock<ApprovalClient['submit']>;
  readonly decide: Mock<ApprovalClient['decide']>;
}

/**
 * A recording double.
 *
 * Each method is a `vi.fn` with a default answer, so a test only spells out the one behaviour it
 * is about and the assertions can still name the exact arguments that were sent.
 */
function double(options: {
  batch?: ApprovalBatch;
  listError?: unknown;
  submitAnswer?: ApprovalDecision;
  submitError?: unknown;
  decideAnswer?: ApprovalDecision;
  decideError?: unknown;
} = {}): Double {
  const list = vi.fn<ApprovalClient['list']>(async () => {
    if (options.listError !== undefined) {
      throw options.listError;
    }
    return options.batch ?? batch();
  });
  const submit = vi.fn<ApprovalClient['submit']>(async () => {
    if (options.submitError !== undefined) {
      throw options.submitError;
    }
    return options.submitAnswer ?? decision();
  });
  const decide = vi.fn<ApprovalClient['decide']>(async () => {
    if (options.decideError !== undefined) {
      throw options.decideError;
    }
    return options.decideAnswer ?? decision({ state: 'approved', id: 1 });
  });
  return { client: { list, submit, decide }, list, submit, decide };
}

/** The four states at once, with counters that agree with the rows. */
function mixedBatch(): ApprovalBatch {
  const rows = [pendingRow(), approvedRow(), deniedRow(), expiredRow()];
  return batch({
    rows,
    total: rows.length,
    pending: 1,
    audit_total: rows.length,
    truncated: false,
  });
}

/** A rejection shaped like the strings Tauri hands back. */
function storeRejection(reason: string, code = 'INTERNAL'): string {
  return JSON.stringify({
    code,
    message: 'the agent store refused',
    details: { reason },
    correlation_id: 'corr-9',
  });
}

describe('ApprovalsPanel / reading the queue', () => {
  it('shows a loading state while the read is in flight, then the counters', async () => {
    let resolve: (value: ApprovalBatch) => void = () => {};
    const list = vi.fn<ApprovalClient['list']>(
      () =>
        new Promise<ApprovalBatch>((done) => {
          resolve = done;
        }),
    );
    const client: ApprovalClient = {
      list,
      submit: vi.fn(async () => decision()),
      decide: vi.fn(async () => decision()),
    };

    render(<ApprovalsPanel client={client} />);

    expect(screen.getByTestId('approvals-loading')).toBeTruthy();
    // The first read always names the page size it asked for, because "no limit" would have made
    // the host pick 200 invisibly.
    expect(list).toHaveBeenCalledWith({ limit: 50 });

    resolve(emptyBatch());
    expect(await screen.findByTestId('approvals-empty')).toBeTruthy();
  });

  it('says 入队不是批准 and never as a permission, in the standing rule line', async () => {
    const { client } = double();
    render(<ApprovalsPanel client={client} />);

    const rule = await screen.findByTestId('approvals-rule');
    expect(rule.textContent).toContain('入队不是批准');
    expect(rule.textContent).toContain('批准也不是权限');
  });

  it('threads a changed limit back into the read', async () => {
    const { client, list } = double({ batch: mixedBatch() });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    fireEvent.change(screen.getByTestId('approvals-limit'), { target: { value: '200' } });

    await waitFor(() => {
      expect(list).toHaveBeenLastCalledWith({ limit: 200 });
    });
  });

  it('says how many rows a truncated page hid', async () => {
    // Two rows visible out of forty: without this line the page would read as "there are two".
    const { client } = double({
      batch: batch({
        rows: [pendingRow(), approvedRow()],
        total: 40,
        pending: 30,
        audit_total: 40,
        truncated: true,
      }),
    });
    render(<ApprovalsPanel client={client} />);

    const notice = await screen.findByTestId('approvals-truncated');
    expect(notice.textContent).toContain('38');
    expect(notice.textContent).toContain('依然待裁决');
  });
});

describe('ApprovalsPanel / empty is not unreadable', () => {
  it('renders an empty queue as an explicit empty state, not as a blank list', async () => {
    const { client } = double({ batch: emptyBatch() });
    render(<ApprovalsPanel client={client} />);

    expect(await screen.findByTestId('approvals-empty')).toBeTruthy();
    expect(screen.getByTestId('approvals-empty-hint').textContent).toContain('不是读取失败');
    // Nothing about this screen may look like a failure.
    expect(screen.queryByTestId('approvals-error')).toBeNull();
    expect(screen.queryByTestId('approvals-rows')).toBeNull();
  });

  it('renders an unavailable store as a failure that says the queue could not be read', async () => {
    const { client } = double({ listError: storeRejection('AGENT_STORE_UNAVAILABLE') });
    render(<ApprovalsPanel client={client} />);

    const card = await screen.findByTestId('approvals-error');
    expect(card.getAttribute('data-reason')).toBe('AGENT_STORE_UNAVAILABLE');
    expect(screen.getByTestId('approvals-error-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('approvals-error-reason').textContent).toBe('AGENT_STORE_UNAVAILABLE');
    expect(screen.getByTestId('approvals-error-not-empty').textContent).toContain('读不出来');
    // The two branches are mutually exclusive: the empty state must not be on screen too.
    expect(screen.queryByTestId('approvals-empty')).toBeNull();
    expect(screen.queryByTestId('approvals-rows')).toBeNull();
  });

  it('offers a retry for an unavailable store, because it may be a transient lock', async () => {
    const { client, list } = double({ listError: storeRejection('AGENT_STORE_UNAVAILABLE') });
    render(<ApprovalsPanel client={client} />);

    const retry = await screen.findByTestId('approvals-error-retry');
    fireEvent.click(retry);

    await waitFor(() => {
      expect(list).toHaveBeenCalledTimes(2);
    });
  });

  it('renders an inconsistent store as a dead end, with no retry button', async () => {
    const { client } = double({ listError: storeRejection('AGENT_STORE_INCONSISTENT') });
    render(<ApprovalsPanel client={client} />);

    const card = await screen.findByTestId('approvals-error');
    expect(card.getAttribute('data-kind')).toBe('not_retryable');
    expect(screen.getByTestId('approvals-error-not-retryable')).toBeTruthy();
    expect(screen.queryByTestId('approvals-error-retry')).toBeNull();
    expect(screen.queryByTestId('approvals-empty')).toBeNull();
  });

  it('explains an unknown queue id without claiming anything was granted', async () => {
    const { client } = double({
      batch: mixedBatch(),
      decideError: storeRejection('approval_queue_not_found', 'INVALID_ARGUMENT'),
    });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    fireEvent.click(screen.getByTestId('approvals-row-1-approve'));

    const card = await screen.findByTestId('approvals-action-error');
    expect(card.getAttribute('data-reason')).toBe('approval_queue_not_found');
    expect(screen.queryByTestId('approvals-answer')).toBeNull();
  });
});

describe('ApprovalsPanel / queued is not granted', () => {
  it('marks a pending row as having no permission, and offers the two decisions', async () => {
    const { client } = double({ batch: mixedBatch() });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    const row = screen.getByTestId('approvals-row-1');
    expect(row.getAttribute('data-state')).toBe('pending');
    expect(row.getAttribute('data-granted')).toBe('false');
    expect(screen.getByTestId('approvals-row-1-state').textContent).toBe('待裁决');
    expect(screen.getByTestId('approvals-row-1-not-granted').textContent).toContain(
      '还没有任何权限',
    );
    expect(screen.getByTestId('approvals-row-1-approve')).toBeTruthy();
    expect(screen.getByTestId('approvals-row-1-deny')).toBeTruthy();
  });

  it('shows a decided row without decision buttons, and the approved row keeps its caveat', async () => {
    const { client } = double({ batch: mixedBatch() });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    // Only a pending row can be decided from here: an approved row has no buttons at all.
    expect(screen.queryByTestId('approvals-row-2-approve')).toBeNull();
    expect(screen.queryByTestId('approvals-row-4-approve')).toBeNull();
    expect(screen.getByTestId('approvals-row-2-decision').textContent).toContain('tick 7');
    // The approval note must not read as a live capability.
    expect(screen.getByTestId('approvals-row-2-grant-scope').textContent).toContain(
      'granted_approval',
    );
    // And the expired row says the clock decided it, not an operator.
    expect(screen.getByTestId('approvals-row-4-expired-note').textContent).toContain('时钟');
  });

  it('approves with the shared tick and no reason, then reports what was recorded', async () => {
    const { client, decide } = double({
      batch: mixedBatch(),
      decideAnswer: decision({ state: 'approved', id: 1, pending: 0, audit_total: 2 }),
    });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    fireEvent.change(screen.getByTestId('approvals-decide-at'), { target: { value: '42' } });
    fireEvent.click(screen.getByTestId('approvals-row-1-approve'));

    await waitFor(() => {
      expect(decide).toHaveBeenCalledWith({ id: 1, decision: 'approve', at: 42 });
    });
    const line = await screen.findByTestId('approvals-answer-line');
    expect(line.textContent).toContain('approved');
    expect(screen.getByTestId('approvals-answer-granted').textContent).toContain('看不到');
  });

  it('denies with the chosen reason and shows the denial word on the record', async () => {
    const { client, decide } = double({
      batch: mixedBatch(),
      decideAnswer: decision({
        state: 'denied',
        id: 1,
        denial: 'approval_policy_forbidden',
        pending: 0,
        audit_total: 2,
      }),
    });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-rows');

    fireEvent.change(screen.getByTestId('approvals-deny-reason'), {
      target: { value: 'approval_policy_forbidden' },
    });
    fireEvent.click(screen.getByTestId('approvals-row-1-deny'));

    await waitFor(() => {
      expect(decide).toHaveBeenCalledWith({
        id: 1,
        decision: 'deny',
        at: 0,
        reason: 'approval_policy_forbidden',
      });
    });
    const denial = await screen.findByTestId('approvals-answer-denial');
    expect(denial.textContent).toContain('approval_policy_forbidden');
    expect(denial.textContent).toContain('不会被执行');
  });
});

describe('ApprovalsPanel / submitting a request', () => {
  it('submits the typed fields and says the request is only queued', async () => {
    const { client, submit } = double({
      batch: emptyBatch(),
      submitAnswer: decision({ id: 7, state: 'pending', pending: 1, audit_total: 1 }),
    });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-empty');

    fireEvent.change(screen.getByTestId('approvals-submit-tool'), {
      target: { value: 'spawn_entity' },
    });
    fireEvent.change(screen.getByTestId('approvals-submit-granted-at'), {
      target: { value: '10' },
    });
    fireEvent.change(screen.getByTestId('approvals-submit-expires-at'), {
      target: { value: '60' },
    });
    fireEvent.change(screen.getByTestId('approvals-submit-note'), {
      target: { value: '放一只鹿进森林' },
    });
    fireEvent.submit(screen.getByTestId('approvals-submit-form'));

    await waitFor(() => {
      expect(submit).toHaveBeenCalledWith({
        tool: 'spawn_entity',
        scope: 'one_shot',
        grantedAt: 10,
        expiresAt: 60,
        note: '放一只鹿进森林',
      });
    });
    const answer = await screen.findByTestId('approvals-answer');
    expect(answer.getAttribute('data-state')).toBe('pending');
    expect(screen.getByTestId('approvals-answer-not-granted').textContent).toContain(
      '入队不是批准',
    );
  });

  it('explains a locally refused submission instead of pretending a row appeared', async () => {
    const { client, submit } = double({
      batch: emptyBatch(),
      submitError: storeRejection('empty-window', 'INVALID_ARGUMENT'),
    });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-empty');

    fireEvent.submit(screen.getByTestId('approvals-submit-form'));

    expect(await screen.findByTestId('approvals-action-error')).toBeTruthy();
    expect(screen.getByTestId('approvals-action-error-reason').textContent).toBe('empty-window');
    // The request did reach the client (which relayed the host's refusal); what must not appear is
    // a receipt that reads like a queued row.
    expect(submit).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('approvals-answer')).toBeNull();
  });

  it('counts the note in bytes and warns before the host would refuse it', async () => {
    const { client } = double({ batch: emptyBatch() });
    render(<ApprovalsPanel client={client} />);
    await screen.findByTestId('approvals-empty');

    fireEvent.change(screen.getByTestId('approvals-submit-note'), {
      target: { value: '世'.repeat(171) },
    });

    const counter = screen.getByTestId('approvals-submit-bytes');
    expect(counter.textContent).toContain('513');
    expect(counter.textContent).toContain('512');
    expect(counter.className).toContain('approvals__bytes--over');
    // The double was never asked: the warning is the only thing this gesture produced.
    expect(screen.queryByTestId('approvals-answer')).toBeNull();
  });
});
