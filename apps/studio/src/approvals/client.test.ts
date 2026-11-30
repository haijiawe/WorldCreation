/**
 * 审批队列客户端的传输层测试。
 *
 * 这些测试在画出任何一个像素之前，就钉住了让面板保持诚实的三个点：
 *
 *   参数形状以 snake_case 走在 `request` 之下，因为宿主声明了
 *     `rename_all = "snake_case"`，而 camel 大小写的键到达时会被当作缺失字段；
 *   `approval_submit` 只能回 `pending` —— 排队从不授予权限；
 *   `approval_decide` 只能回它自己的决定所蕴含的状态 —— 一次拒绝若被
 *     以 `approved` 回应，就是客户端宁可拒绝也不照实渲染的谎话。
 *
 * 一切都对着 `invoke` 本身断言，所以一条页面根本不会发出的请求
 * 没法靠“看起来合理”通过。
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

/** 被测客户端；每个测试各建一个，因为 `invoke` 是它唯一持有的状态。 */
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
    // 失败信息会点名所违背的不变量，所以一行日志就足够看清发生了什么。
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
    // 不只是“没有成功”：宿主压根没被问过。
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('counts the note limit in UTF-8 bytes, not characters', async () => {
    // 170 个中文字符是 510 字节，能通过；171 个是 513 字节，过不了。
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
    // 总数九行中的一行，但 `truncated: false` —— 页面会就此说“就这些”。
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
