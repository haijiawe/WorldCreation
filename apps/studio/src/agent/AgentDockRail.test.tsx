/**
 * Agent 栏的收起态与三态文案。
 *
 * 收起不等于隐藏待办：栏收起来以后，右侧那条窄边上必须还能读到「有几条在等人裁决」，
 * 否则折叠就等于把待办藏了。这一份测试盯的就是那一个数字，以及写动作进行中时栏里说了什么。
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { AgentDock } from './AgentDock';
import type { AiStatusClient } from '../ai/client';
import type { AiStatus } from '../ai/status';
import type { ApprovalClient, ApprovalDecision, ApprovalRequest } from '../approvals/client';
import { batch, decision, pendingRow } from '../approvals/fixtures';

function aiStatus(overrides: Partial<AiStatus> = {}): AiStatus {
  return {
    enabled: false,
    mode: 'disabled',
    queued: 0,
    in_flight: 0,
    proposals_accepted: '0',
    proposals_rejected: '0',
    proposals_expired: '0',
    requests_dropped: '0',
    last_error: null,
    model_id: null,
    last_latency_ms: null,
    ...overrides,
  };
}

function aiClientOf(current: AiStatus): AiStatusClient {
  return {
    status: async () => current,
    setEnabled: async (enabled: boolean) => ({ ...current, enabled }),
  };
}

function clientOf(
  rows: readonly ApprovalRequest[],
  submit?: ApprovalClient['submit'],
  decide?: ApprovalClient['decide'],
): ApprovalClient {
  return {
    list: async () => batch({ rows: [...rows], total: rows.length }),
    submit: submit ?? (async () => decision()),
    decide:
      decide ??
      (async (input) =>
        decision({
          id: input.id,
          state: input.decision === 'approve' ? 'approved' : 'denied',
          denial: input.decision === 'deny' ? (input.reason ?? null) : null,
        })),
  };
}

/** 五条待批，超过栏内摊开上限（3），所以徽章上的数字必须由 `pending` 来，而不是行数。 */
function fivePending(): ApprovalRequest[] {
  return [1, 2, 3, 4, 5].map((id) => pendingRow({ id }));
}

interface Deferred<T> {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

describe('收起态的待批徽章', () => {
  it('收起后窄边上仍然显示待批数', async () => {
    render(
      <AgentDock
        approvalClient={clientOf(fivePending())}
        aiClient={aiClientOf(aiStatus())}
        initialMode="collapsed"
      />,
    );

    const rail = screen.getByTestId('agent-dock-rail');
    expect(rail).toBeTruthy();

    const badge = await screen.findByTestId('agent-dock-rail-badge');
    await waitFor(() => {
      expect(badge.textContent).toBe('5');
    });
    // 收起的栏里没有展开态的分区——只留数字。
    expect(screen.queryByTestId('agent-dock-queue')).toBeNull();
  });

  it('队列为空时徽章显示 0，而不是消失', async () => {
    render(
      <AgentDock
        approvalClient={clientOf([])}
        aiClient={aiClientOf(aiStatus())}
        initialMode="collapsed"
      />,
    );

    const badge = await screen.findByTestId('agent-dock-rail-badge');
    await waitFor(() => {
      // 0 也是一个事实：读到了，而且没人等。徽章消失会被读成「还没读到」。
      expect(badge.textContent).toBe('0');
    });
  });

  it('读失败时徽章不出现（不知道就是不知道，不写 0）', async () => {
    const failing: ApprovalClient = {
      list: async () => {
        throw new Error('agent store unavailable');
      },
      submit: async () => decision(),
      decide: async () => decision(),
    };
    render(
      <AgentDock
        approvalClient={failing}
        aiClient={aiClientOf(aiStatus())}
        initialMode="collapsed"
      />,
    );

    await screen.findByTestId('agent-dock-rail');
    expect(screen.queryByTestId('agent-dock-rail-badge')).toBeNull();
  });
});

describe('「这一栏做不到什么」', () => {
  it('默认收起，点开才看到说明', async () => {
    render(<AgentDock approvalClient={clientOf(fivePending())} aiClient={aiClientOf(aiStatus())} />);

    const section = screen.getByTestId('agent-dock-scope-note');
    expect(section.tagName).toBe('DETAILS');
    // 默认收起：说明是背景，不该占着栏的常驻高度。
    expect((section as HTMLDetailsElement).open).toBe(false);

    const summary = screen.getByTestId('agent-dock-scope-summary');
    expect(summary.textContent).toContain('做不到什么');

    // 正文必须说清「没有对话回路」，这是这一栏不许画聊天记录的根据。
    const body = screen.getByTestId('agent-dock-scope-body');
    expect(body.textContent).toContain('没有模型回路');
    expect(body.textContent).toContain('入队不等于放行');
  });

  it('栏内没有任何聊天形态的界面', async () => {
    render(<AgentDock approvalClient={clientOf(fivePending())} aiClient={aiClientOf(aiStatus())} />);
    await screen.findByTestId('agent-dock-queue');

    // 宿主没有对话/规划命令，所以栏里不该出现聊天输入框或消息列表。
    expect(screen.queryByTestId('agent-dock-chat')).toBeNull();
    expect(screen.queryByTestId('agent-dock-composer')).toBeNull();
    // 栏里一个文本框都不该有：提交表单只在审批队列页，栏里没有「消息」也没有「请求说明」。
    expect(screen.queryAllByRole('textbox')).toHaveLength(0);
  });
});

describe('写动作三态', () => {
  it('进行中：写明正在批准哪一条，回执还没出现', async () => {
    const gate = deferred<ApprovalDecision>();
    const decide = vi.fn<ApprovalClient['decide']>(() => gate.promise);
    render(
      <AgentDock
        approvalClient={clientOf(fivePending(), undefined, decide)}
        aiClient={aiClientOf(aiStatus())}
      />,
    );
    await screen.findByTestId('agent-dock-queue');

    fireEvent.click(screen.getByTestId('agent-dock-approve-1'));

    const running = await screen.findByTestId('agent-dock-running');
    expect(running.textContent).toContain('正在批准 #1');
    expect(screen.queryByTestId('agent-dock-notice')).toBeNull();

    await act(async () => {
      gate.resolve(decision({ id: 1, state: 'approved', pending: 4 }));
      await gate.promise;
    });

    const notice = await screen.findByTestId('agent-dock-notice');
    expect(notice.textContent).toContain('已批准');
    expect(screen.queryByTestId('agent-dock-running')).toBeNull();
  });

  it('失败：显示原因词，并且没有成功回执', async () => {
    const decide = vi.fn<ApprovalClient['decide']>(async () => {
      throw new Error(
        JSON.stringify({
          code: 'INTERNAL',
          message: 'nope',
          correlation_id: 'corr-1',
          details: { reason: 'approval_stale_world' },
        }),
      );
    });
    render(
      <AgentDock
        approvalClient={clientOf(fivePending(), undefined, decide)}
        aiClient={aiClientOf(aiStatus())}
      />,
    );
    await screen.findByTestId('agent-dock-queue');

    fireEvent.click(screen.getByTestId('agent-dock-approve-1'));

    const failure = await screen.findByTestId('agent-dock-failure');
    expect(failure.textContent).toContain('approval_stale_world');
    expect(screen.queryByTestId('agent-dock-notice')).toBeNull();
    expect(screen.queryByTestId('agent-dock-running')).toBeNull();
  });
});
