/**
 * Agent 常驻栏的测试。
 *
 * 读的时候先看这两组，它们才是这一栏存在的理由：
 *
 *   * 「空队列」与「读不出来」必须长得不一样。前者是 `total 0 / pending 0`，后者是
 *     `agent.sqlite` 打不开。如果两种情况渲染成同一片空白，那这块栏就会在存储坏掉时替
 *     一个读不出东西的队列背书——JOB-0061 里审批面板正是为了避免这件事才分开写。
 *   * 「一处入口」。提交表单只在审批队列页，窄栏里不挂第二份草稿；栏里只读、只裁决、只跳转。
 *
 * 替身（double）记录每一次调用，所以每个测试除了断言界面，也在钉「哪些东西真的会跨过 IPC」。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi, type Mock } from 'vitest';

import { AgentDock } from './AgentDock';
import type {
  ApprovalBatch,
  ApprovalClient,
  ApprovalDecision,
  ApprovalRequest,
} from '../approvals/client';
import { batch, decision, emptyBatch, pendingRow } from '../approvals/fixtures';
import type { AiStatus } from '../ai/status';
import { createMockAiClient } from '../ai/client';

/** 侧车关闭、没有模型：这是新装机的默认状态，也是截图里那一份。 */
const AI_OFF: AiStatus = {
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
};

interface Double {
  readonly client: ApprovalClient;
  readonly list: Mock<ApprovalClient['list']>;
  readonly submit: Mock<ApprovalClient['submit']>;
  readonly decide: Mock<ApprovalClient['decide']>;
}

/**
 * 记录型替身。
 *
 * 每个方法都是带默认答案的 `vi.fn`，测试只写它关心的那一件事，断言仍能点名真正发出去的参数。
 */
function double(
  options: {
    batch?: ApprovalBatch;
    listError?: unknown;
    submitAnswer?: ApprovalDecision;
    submitError?: unknown;
    decideAnswer?: ApprovalDecision;
    decideError?: unknown;
  } = {},
): Double {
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
    return options.decideAnswer ?? decision({ id: 1, state: 'approved', pending: 0 });
  });
  return { client: { list, submit, decide }, list, submit, decide };
}

/** 把栏渲染出来；AI 客户端默认给「关着」的那份状态。 */
function renderDock(
  client: ApprovalClient,
  options: {
    aiClient?: ReturnType<typeof createMockAiClient>;
    onOpenApprovals?: () => void;
    initialMode?: 'open' | 'collapsed';
  } = {},
) {
  const aiClient = options.aiClient ?? createMockAiClient(AI_OFF);
  render(
    <AgentDock
      approvalClient={client}
      aiClient={aiClient}
      {...(options.onOpenApprovals === undefined
        ? {}
        : { onOpenApprovals: options.onOpenApprovals })}
      {...(options.initialMode === undefined ? {} : { initialMode: options.initialMode })}
    />,
  );
  return { aiClient };
}

/**
 * 一个宿主拒绝的替身。
 *
 * 形状按 `app-api` 的 `ApiError`：`reason` 在 `details.reason` 里，而不是顶层——`readApprovalReason`
 * 只认那个位置，所以测试也必须从那里给，否则测的是另一个对象。
 */
function hostFailure(code: string, reason: string, message: string) {
  return {
    code,
    message,
    correlation_id: `corr-${reason}`,
    details: { reason },
  };
}

describe('AgentDock', () => {
  it('mount 时各读一次：队列一次、AI 状态一次', async () => {
    const recorder = double({ batch: emptyBatch() });
    const status = vi.fn(async () => AI_OFF);
    renderDock(recorder.client, { aiClient: createMockAiClient(AI_OFF, { onStatus: status }) });

    await waitFor(() => {
      expect(screen.getByTestId('agent-dock-queue-empty')).toBeTruthy();
    });
    expect(recorder.list).toHaveBeenCalledTimes(1);
    expect(status).toHaveBeenCalledTimes(1);
  });

  it('空队列与读不出来长得不一样', async () => {
    // 先渲染一个真的空队列：文案必须说「队列是空的」，并给出计数。
    renderDock(double({ batch: emptyBatch() }).client);
    const empty = await screen.findByTestId('agent-dock-queue-empty');
    expect(empty.textContent).toContain('总数 0 条');
    expect(empty.textContent).toContain('不是读不出来');
    expect(screen.queryByTestId('agent-dock-queue-error')).toBeNull();
  });

  it('队列读不出来时给出原因词，而不是一片空白', async () => {
    // 这一条是整块栏存在的理由：存储打不开不能渲染成「没有待审批」。
    const failure = hostFailure(
      'INTERNAL',
      'AGENT_STORE_UNAVAILABLE',
      'the agent store could not be opened',
    );
    renderDock(double({ listError: failure }).client);

    const error = await screen.findByTestId('agent-dock-queue-error');
    expect(error.textContent).toContain('AGENT_STORE_UNAVAILABLE');
    expect(screen.queryByTestId('agent-dock-queue-empty')).toBeNull();
  });

  it('批准只发 decision，不带原因', async () => {
    const recorder = double({ batch: batch({ rows: [pendingRow({ id: 7 })] }) });
    renderDock(recorder.client);

    fireEvent.click(await screen.findByTestId('agent-dock-approve-7'));

    await waitFor(() => {
      expect(recorder.decide).toHaveBeenCalledTimes(1);
    });
    const sent = recorder.decide.mock.calls[0]?.[0];
    expect(sent?.id).toBe(7);
    expect(sent?.decision).toBe('approve');
    // 宿主拒绝「批准时带原因」，所以这个键必须不存在，而不是空串。
    expect(sent !== undefined && 'reason' in sent).toBe(false);
  });

  it('驳回必须带闭集里的原因', async () => {
    const recorder = double({ batch: batch({ rows: [pendingRow({ id: 9 })] }) });
    renderDock(recorder.client);

    fireEvent.change(await screen.findByTestId('agent-dock-reason-9'), {
      target: { value: 'approval_risk_too_high' },
    });
    fireEvent.click(screen.getByTestId('agent-dock-deny-9'));

    await waitFor(() => {
      expect(recorder.decide).toHaveBeenCalledTimes(1);
    });
    const sent = recorder.decide.mock.calls[0]?.[0];
    expect(sent?.decision).toBe('deny');
    expect(sent?.reason).toBe('approval_risk_too_high');
  });

  it('裁决完立刻重读队列：批完的那一行不该还挂在「待审批」里', async () => {
    const recorder = double({ batch: batch({ rows: [pendingRow({ id: 3 })] }) });
    renderDock(recorder.client);

    fireEvent.click(await screen.findByTestId('agent-dock-approve-3'));

    await waitFor(() => {
      expect(recorder.list).toHaveBeenCalledTimes(2);
    });
  });

  it('窄栏里不再挂提交表单，只把用户送到唯一入口', async () => {
    const recorder = double({ batch: emptyBatch() });
    const openApprovals = vi.fn();
    renderDock(recorder.client, { onOpenApprovals: openApprovals });
    await screen.findByTestId('agent-dock-queue-empty');

    // 表单只在审批队列页：窄栏里再挂一份就是两份互不可见的草稿。
    expect(screen.queryByTestId('approvals-submit-form')).toBeNull();
    expect(screen.queryAllByRole('textbox')).toHaveLength(0);

    fireEvent.click(screen.getByTestId('agent-dock-open-submit'));
    expect(openApprovals).toHaveBeenCalledTimes(1);
    // 没有提交动作跨过 IPC：跳转不改队列。
    expect(recorder.submit).not.toHaveBeenCalled();
  });

  it('没有跳转目标时说明白，而不是画一颗按不动的按钮', async () => {
    renderDock(double({ batch: emptyBatch() }).client);
    await screen.findByTestId('agent-dock-queue-empty');

    expect(screen.queryByTestId('agent-dock-open-submit')).toBeNull();
    expect(screen.getByTestId('agent-dock-submit-nowhere').textContent).toContain('审批队列页');
  });

  it('写动作失败时把原因显示出来，而不是静默', async () => {
    const failure = hostFailure('BACKPRESSURE', 'approval_queue_full', 'the queue is full');
    const recorder = double({ batch: batch({ rows: [pendingRow({ id: 4 })] }), decideError: failure });
    renderDock(recorder.client);

    fireEvent.click(await screen.findByTestId('agent-dock-approve-4'));

    const shown = await screen.findByTestId('agent-dock-failure');
    expect(shown.textContent).toContain('approval_queue_full');
  });

  it('折叠后只剩一条窄边，再点一次展开', async () => {
    renderDock(double({ batch: emptyBatch() }).client);

    await screen.findByTestId('agent-dock-queue-empty');
    expect(screen.queryByTestId('agent-dock-rail')).toBeNull();

    fireEvent.click(screen.getByTestId('agent-dock-toggle'));
    expect(screen.getByTestId('agent-dock-rail')).toBeTruthy();
    expect(screen.queryByTestId('agent-dock-queue')).toBeNull();

    fireEvent.click(screen.getByTestId('agent-dock-toggle'));
    expect(await screen.findByTestId('agent-dock-queue')).toBeTruthy();
  });

  it('AI 开关发的是取反后的布尔值', async () => {
    const setEnabled = vi.fn(async (enabled: boolean) => ({ ...AI_OFF, enabled }));
    renderDock(double().client, {
      aiClient: createMockAiClient(AI_OFF, { onSetEnabled: setEnabled }),
    });

    const toggle = await screen.findByTestId('agent-dock-ai-toggle');
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(setEnabled).toHaveBeenCalledWith(true);
    });
    const label = await screen.findByTestId('agent-dock-ai-enabled');
    expect(label.textContent).toBe('已开启');
  });

  it('没有 onOpenApprovals 时不给「完整队列」这个死按钮', async () => {
    renderDock(double({ batch: emptyBatch() }).client);
    await screen.findByTestId('agent-dock-queue-empty');
    expect(screen.queryByTestId('agent-dock-open-approvals')).toBeNull();
  });

  it('给了 onOpenApprovals 就能跳过去', async () => {
    const onOpenApprovals = vi.fn();
    renderDock(double({ batch: emptyBatch() }).client, { onOpenApprovals });
    fireEvent.click(await screen.findByTestId('agent-dock-open-approvals'));
    expect(onOpenApprovals).toHaveBeenCalledTimes(1);
  });

  it('最多摊开三条待审批，剩下的引导去完整队列', async () => {
    const rows: ApprovalRequest[] = [1, 2, 3, 4, 5].map((id) => pendingRow({ id }));
    renderDock(double({ batch: batch({ rows, pending: 5 }) }).client);

    await screen.findByTestId('agent-dock-rows');
    expect(screen.getByTestId('agent-dock-row-1')).toBeTruthy();
    expect(screen.getByTestId('agent-dock-row-3')).toBeTruthy();
    expect(screen.queryByTestId('agent-dock-row-4')).toBeNull();
    expect(screen.getByTestId('agent-dock-pending').textContent).toBe('5');
  });
});
