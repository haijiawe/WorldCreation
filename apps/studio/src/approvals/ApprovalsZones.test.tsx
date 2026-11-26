/**
 * 三区审批页的行为测试：键盘裁决、闭集理由、写动作三态、筛选与审计排序。
 *
 * 这里刻意不复用 `ApprovalsPanel.test.tsx` 的辅助函数，而是各写一份：那份测试守的是
 * 「旧的单表接口还在」；这份守的是新结构——待批与已决分开、键盘能裁决、驳回理由进不了自由文本、
 * 以及「已入队」与「已批准」是两种不同回执。两份测试的 client 替身形状不同是正常的。
 */
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApprovalsPanel } from './ApprovalsPanel';
import {
  APPROVAL_TOOLS,
  DENIAL_REASONS,
  type ApprovalClient,
  type ApprovalDecision,
  type ApprovalRequest,
} from './client';
import {
  approvedRow,
  batch,
  decision,
  deniedRow,
  expiredRow,
  pendingRow,
} from './fixtures';

/** 四条行，覆盖一个待批与三种终态；裁决 tick 递增，用来验证倒序。 */
function mixedRows(): ApprovalRequest[] {
  return [pendingRow(), approvedRow(), deniedRow(), expiredRow()];
}

interface ClientOptions {
  readonly rows?: readonly ApprovalRequest[];
  readonly submit?: ApprovalClient['submit'];
  readonly decide?: ApprovalClient['decide'];
  readonly listError?: unknown;
}

function clientOf(options: ClientOptions = {}): ApprovalClient {
  const rows = options.rows ?? [pendingRow()];
  return {
    list: async () => batch({ rows: [...rows] }),
    submit: options.submit ?? (async () => decision()),
    decide:
      options.decide ??
      (async (input) =>
        decision({
          id: input.id,
          state: input.decision === 'approve' ? 'approved' : 'denied',
          denial: input.decision === 'deny' ? (input.reason ?? null) : null,
        })),
  };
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

/** 把「等待队列就绪」收成一行，避免每个用例都重复写。 */
async function ready(): Promise<void> {
  await screen.findByTestId('approvals-rows');
}

describe('三区结构', () => {
  it('待批队列只放 pending，已决审计按裁决 tick 倒序', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();

    const queue = screen.getByTestId('approvals-queue-zone');
    const audit = screen.getByTestId('approvals-audit-zone');

    // 待批区：只有 #1。
    expect(within(queue).getByTestId('approvals-row-1')).toBeTruthy();
    expect(within(queue).queryByTestId('approvals-row-2')).toBeNull();
    expect(within(queue).queryByTestId('approvals-row-3')).toBeNull();

    // 审计区：三条终态，decided_at 9 → 8 → 7。
    const decided = Array.from(
      audit.querySelectorAll('li[data-testid^="approvals-row-"]'),
    ).map((element) => element.getAttribute('data-decided-at'));
    expect(decided).toEqual(['9', '8', '7']);

    // 计数各自独立：待批 1 条，审计 3 条。
    expect(screen.getByTestId('approvals-queue-count').textContent).toBe('1');
    expect(screen.getByTestId('approvals-audit-count').textContent).toBe('3');
  });

  it('审计行分开写清裁决人、裁决 tick 与理由；过期归因于时钟', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();
    const audit = screen.getByTestId('approvals-audit-zone');

    expect(within(audit).getByTestId('approvals-row-2-decision').textContent).toContain('tick 7');
    expect(within(audit).getByTestId('approvals-row-2-decider').textContent).toContain('操作员');

    expect(within(audit).getByTestId('approvals-row-3-decision').textContent).toContain('已拒绝');
    expect(
      within(audit).getByTestId('approvals-row-3-denial').textContent,
    ).toContain('approval_policy_forbidden');

    // 批准没有理由字段：不许替宿主编一句「为什么批准」。
    expect(
      within(audit).getByTestId('approvals-row-2-approval-reason').textContent,
    ).toContain('没有这一项');
    expect(within(audit).queryByTestId('approvals-row-2-denial')).toBeNull();

    // 过期不是被拒绝：裁决人是时钟，没有操作员参与。
    expect(
      within(audit).getByTestId('approvals-row-4-decider').textContent,
    ).toContain('时钟');
    expect(within(audit).queryByTestId('approvals-row-4-denial')).toBeNull();

  });
});

describe('键盘裁决', () => {
  const three = [
    pendingRow({ id: 11, tool: 'echo' }),
    pendingRow({ id: 12, tool: 'fetch_url' }),
    pendingRow({ id: 13, tool: 'echo' }),
  ];

  it('j/k 移动光标并夹在首尾之间', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: three })} />);
    const list = await screen.findByTestId('approvals-rows');

    const cursorOf = (id: number): string | null =>
      within(list).getByTestId(`approvals-row-${id}`).getAttribute('data-cursor');

    expect(cursorOf(11)).toBe('true');

    fireEvent.keyDown(list, { key: 'j' });
    expect(cursorOf(12)).toBe('true');
    expect(cursorOf(11)).toBe('false');

    // 越界不再移动：第 3 条之后仍是第 3 条。
    fireEvent.keyDown(list, { key: 'j' });
    fireEvent.keyDown(list, { key: 'j' });
    expect(cursorOf(13)).toBe('true');

    fireEvent.keyDown(list, { key: 'k' });
    expect(cursorOf(12)).toBe('true');

    // 方向键与 j/k 等价。
    fireEvent.keyDown(list, { key: 'ArrowUp' });
    expect(cursorOf(11)).toBe('true');
    fireEvent.keyDown(list, { key: 'ArrowDown' });
    expect(cursorOf(12)).toBe('true');
  });

  it('回车批准当前行，不发 reason 键', async () => {
    const decide = vi.fn<ApprovalClient['decide']>(async (input) =>
      decision({ id: input.id, state: 'approved' }),
    );
    render(<ApprovalsPanel client={clientOf({ rows: three, decide })} />);
    const list = await screen.findByTestId('approvals-rows');

    fireEvent.keyDown(list, { key: 'j' });
    fireEvent.keyDown(list, { key: 'Enter' });

    await waitFor(() => {
      expect(decide).toHaveBeenCalledTimes(1);
    });
    const sent = decide.mock.calls[0][0];
    expect(sent.id).toBe(12);
    expect(sent.decision).toBe('approve');
    expect('reason' in sent).toBe(false);
  });

  it('退格驳回当前行，并带上选中的闭集理由', async () => {
    const decide = vi.fn<ApprovalClient['decide']>(async (input) =>
      decision({ id: input.id, state: 'denied', denial: input.reason ?? null }),
    );
    render(<ApprovalsPanel client={clientOf({ rows: three, decide })} />);
    await ready();

    const reason = screen.getByTestId('approvals-deny-reason');
    fireEvent.change(reason, { target: { value: 'approval_risk_too_high' } });
    fireEvent.keyDown(screen.getByTestId('approvals-rows'), { key: 'Backspace' });

    await waitFor(() => {
      expect(decide).toHaveBeenCalledTimes(1);
    });
    expect(decide.mock.calls[0][0]).toMatchObject({
      id: 11,
      decision: 'deny',
      reason: 'approval_risk_too_high',
    });
  });

  it('焦点在输入框或按钮上时键盘不裁决', async () => {
    const decide = vi.fn<ApprovalClient['decide']>(async (input) =>
      decision({ id: input.id, state: 'approved' }),
    );
    render(<ApprovalsPanel client={clientOf({ rows: three, decide })} />);
    await ready();

    // 在 tick 输入框里敲 j / 回车 / 退格：这三个键属于输入框，不该裁决任何行。
    const tickInput = screen.getByTestId('approvals-decide-at');
    fireEvent.keyDown(tickInput, { key: 'j' });
    fireEvent.keyDown(tickInput, { key: 'Enter' });
    fireEvent.keyDown(tickInput, { key: 'Backspace' });

    // 批准按钮上的回车同样属于按钮本身。
    fireEvent.keyDown(screen.getByTestId('approvals-row-11-approve'), { key: 'Enter' });

    expect(decide).not.toHaveBeenCalled();
  });
});

describe('闭集驳回理由', () => {
  it('只有一个六项下拉，没有可以手写理由的入口', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();

    const select = screen.getByTestId('approvals-deny-reason');
    expect(select.tagName).toBe('SELECT');
    const values = Array.from(select.querySelectorAll('option')).map(
      (option) => (option as HTMLOptionElement).value,
    );
    expect(values).toEqual([...DENIAL_REASONS]);
    expect(values).toHaveLength(6);

    // 拒绝理由不许有自由文本入口：没有同名的 input，也没有 textarea 可以写理由。
    expect(screen.queryByTestId('approvals-deny-reason-input')).toBeNull();
    const textareas = Array.from(document.querySelectorAll('textarea')).map(
      (element) => element.getAttribute('data-testid') ?? '',
    );
    expect(textareas.some((id) => id.includes('reason'))).toBe(false);
  });
});

describe('写动作三态', () => {
  it('进行中：按钮禁用，并写明正在做什么', async () => {
    const gate = deferred<ApprovalDecision>();
    const submit = vi.fn<ApprovalClient['submit']>(() => gate.promise);
    render(<ApprovalsPanel client={clientOf({ submit })} />);
    await ready();

    fireEvent.submit(screen.getByTestId('approvals-submit-form'));

    const running = await screen.findByTestId('approvals-write-running');
    expect(running.textContent).toContain('正在提交');
    expect((screen.getByTestId('approvals-submit') as HTMLButtonElement).disabled).toBe(true);
    // 进行中不得同时出现成功回执或失败卡片。
    expect(screen.queryByTestId('approvals-answer')).toBeNull();
    expect(screen.queryByTestId('approvals-action-error')).toBeNull();

    await act(async () => {
      gate.resolve(decision());
      await gate.promise;
    });

    await waitFor(() => {
      expect(screen.getByTestId('approvals-answer')).toBeTruthy();
    });
    expect(screen.queryByTestId('approvals-write-running')).toBeNull();
  });

  it('提交成功说的是「已入队」，不是「已批准」', async () => {
    render(<ApprovalsPanel client={clientOf({})} />);
    await ready();

    fireEvent.submit(screen.getByTestId('approvals-submit-form'));

    const answer = await screen.findByTestId('approvals-answer');
    expect(answer.getAttribute('data-kind')).toBe('queued');
    expect(answer.getAttribute('data-state')).toBe('pending');
    expect(screen.getByTestId('approvals-answer-title').textContent).toBe('已入队');
    expect(screen.getByTestId('approvals-answer-not-granted')).toBeTruthy();
    expect(screen.queryByTestId('approvals-answer-granted')).toBeNull();
    expect(answer.textContent).not.toContain('已批准');
  });

  it('批准成功说的是「已批准」，且不宣称调用已经执行', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();

    fireEvent.click(screen.getByTestId('approvals-row-1-approve'));

    const answer = await screen.findByTestId('approvals-answer');
    expect(answer.getAttribute('data-kind')).toBe('approved');
    expect(screen.getByTestId('approvals-answer-title').textContent).toBe('已批准');
    expect(screen.getByTestId('approvals-answer-granted').textContent).toContain('不宣称');
    expect(screen.queryByTestId('approvals-answer-not-granted')).toBeNull();
    // 「已入队」这个说法在裁决回执里不该出现。
    expect(answer.textContent).not.toContain('已入队');
  });

  it('失败显示 details.reason 的原因词，且不留下成功回执', async () => {
    const failure = {
      code: 'UNKNOWN',
      message: 'host rejected the write',
      correlation_id: 'corr-9',
      details: { reason: 'approval_queue_full' },
    };
    const submit = vi.fn<ApprovalClient['submit']>(async () => {
      throw new Error(JSON.stringify(failure));
    });
    render(<ApprovalsPanel client={clientOf({ submit })} />);
    await ready();

    fireEvent.submit(screen.getByTestId('approvals-submit-form'));

    const card = await screen.findByTestId('approvals-action-error');
    expect(card.getAttribute('data-reason')).toBe('approval_queue_full');
    expect(screen.getByTestId('approvals-action-error-reason').textContent).toContain(
      'approval_queue_full',
    );
    expect(screen.queryByTestId('approvals-answer')).toBeNull();
    expect(screen.queryByTestId('approvals-write-running')).toBeNull();
  });
});

describe('筛选栏', () => {
  it('状态筛选只作用于本页已读到的行，并可一键重置', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();

    fireEvent.change(screen.getByTestId('approvals-filter-status'), {
      target: { value: 'denied' },
    });

    const queue = screen.getByTestId('approvals-queue-zone');
    const audit = screen.getByTestId('approvals-audit-zone');
    expect(within(queue).getByTestId('approvals-queue-empty')).toBeTruthy();
    expect(within(audit).getByTestId('approvals-row-3')).toBeTruthy();
    expect(within(audit).queryByTestId('approvals-row-2')).toBeNull();
    // 分母必须说清：筛选后 1 条 / 本页读到 4 条。
    expect(screen.getByTestId('approvals-filter-summary').textContent).toContain('4');

    fireEvent.click(screen.getByTestId('approvals-filter-reset'));
    expect(within(screen.getByTestId('approvals-queue-zone')).getByTestId('approvals-row-1')).toBeTruthy();
    expect(within(screen.getByTestId('approvals-audit-zone')).getByTestId('approvals-row-2')).toBeTruthy();
  });

  it('工具筛选用本页出现过的工具名收口', async () => {
    render(<ApprovalsPanel client={clientOf({ rows: mixedRows() })} />);
    await ready();

    fireEvent.change(screen.getByTestId('approvals-filter-tool'), {
      target: { value: APPROVAL_TOOLS[1] },
    });
    // 四条 fixture 都是 echo，换成其它工具后本页一条都不剩。
    expect(screen.getByTestId('approvals-filter-summary').textContent).toContain('0');
    expect(screen.queryByTestId('approvals-rows')).toBeNull();
  });

  it('时间窗按半开区间 [granted_at, expires_at) 判相位', async () => {
    const row = pendingRow({ id: 31, granted_at: 5, expires_at: 100 });
    render(<ApprovalsPanel client={clientOf({ rows: [row] })} />);
    await ready();

    const windowLabel = (): string =>
      screen.getByTestId('approvals-row-31-window').textContent ?? '';

    // 默认裁决 tick 是 0，早于 granted_at：窗口还没开始。
    expect(windowLabel()).toContain('窗口还没开始');

    fireEvent.change(screen.getByTestId('approvals-decide-at'), { target: { value: '5' } });
    expect(windowLabel()).toContain('窗口仍开着');

    // 右端是开区间：tick 等于 expires_at 时已经关闭。
    fireEvent.change(screen.getByTestId('approvals-decide-at'), { target: { value: '100' } });
    expect(windowLabel()).toContain('窗口已关闭');

    fireEvent.change(screen.getByTestId('approvals-filter-window'), {
      target: { value: 'ended' },
    });
    expect(
      within(screen.getByTestId('approvals-queue-zone')).getByTestId('approvals-row-31'),
    ).toBeTruthy();

    fireEvent.change(screen.getByTestId('approvals-filter-window'), {
      target: { value: 'open' },
    });
    expect(
      within(screen.getByTestId('approvals-queue-zone')).getByTestId('approvals-queue-empty'),
    ).toBeTruthy();
  });
});
