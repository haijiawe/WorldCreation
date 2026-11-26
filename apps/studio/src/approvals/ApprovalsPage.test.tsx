/**
 * 页面级断言：标题归页面，面板不再画第二遍。
 *
 * 这条测试守的是一屏一个标题这件事本身，不是某个类名——所以它数的是文本出现次数。把面板标题
 * 加回来、或者把副标题再复制进面板，都会让它红。第二条钉住默认值：面板被单独使用时仍然自洽，
 * 不会因为页面不需要标题就变成一段没有名字的表单。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { ApprovalClient } from './client';
import { ApprovalsPanel } from './ApprovalsPanel';
import { ApprovalsPage } from './ApprovalsPage';
import { batch, decision, emptyBatch, pendingRow } from './fixtures';

/** 只读队列的客户端：这份测试关于标题，不该有裁决动作被触发。 */
function silentClient(): ApprovalClient {
  return {
    list: vi.fn(async () => emptyBatch()),
    submit: vi.fn(async () => decision()),
    decide: vi.fn(async () => decision()),
  };
}

describe('ApprovalsPage / 一屏一个标题', () => {
  it('页面标题只出现一次，面板不再重复同一句副标题', async () => {
    const { container } = render(<ApprovalsPage client={silentClient()} />);

    await screen.findByTestId('panel-approvals');

    const text = container.textContent ?? '';
    expect(text.match(/审批队列/g) ?? []).toHaveLength(1);
    expect(text.match(/进程级队列/g) ?? []).toHaveLength(1);
    // 面板内的块标题是 h2，所以这里不能只数「没有 h2」；要守的是「没有同名标题」：
    // 「审批队列」四个字在整页出现一次，且没有任何 h2 叫这个名字。
    expect(screen.queryAllByRole('heading', { level: 2, name: '审批队列' })).toHaveLength(0);
  });

  it('面板单独使用时保留自己的 h2 与说明', async () => {
    render(<ApprovalsPanel client={silentClient()} />);

    await screen.findByTestId('panel-approvals');

    expect(screen.getByRole('heading', { level: 2, name: '审批队列' })).toBeTruthy();
    expect(screen.getByText(/进程级队列/)).toBeTruthy();
  });
});

describe('ApprovalsPage / 分块（JOB-0084）', () => {
  it('四块各有标题，且裁决参数排在它裁决的队列之前', async () => {
    const withRows: ApprovalClient = {
      list: vi.fn(async () => batch({ rows: [pendingRow()], total: 1, pending: 1, audit_total: 0 })),
      submit: vi.fn(async () => decision()),
      decide: vi.fn(async () => decision()),
    };
    render(<ApprovalsPage client={withRows} />);

    await screen.findByTestId('approvals-queue-zone');

    // 两个区与小标题带计数，所以按前缀匹配。
    for (const name of ['读取与分页', '筛选', '裁决', '待批队列', '已决审计', '提交一条审批请求']) {
      expect(screen.getByRole('heading', { name: new RegExp('^' + name) })).toBeTruthy();
    }

    // 顺序：读 → 筛 → 决 → 入队。裁决参数必须紧挨着队列，而不是排在筛选之前。
    const order = [
      screen.getByTestId('approvals-block-read'),
      screen.getByTestId('approvals-filters'),
      screen.getByTestId('approvals-decide-params'),
      screen.getByTestId('approvals-queue-zone'),
      screen.getByTestId('approvals-submit-form'),
    ];
    for (let i = 1; i < order.length; i += 1) {
      const previous = order[i - 1];
      const current = order[i];
      expect(previous.compareDocumentPosition(current) & Node.DOCUMENT_POSITION_FOLLOWING).toBe(
        Node.DOCUMENT_POSITION_FOLLOWING,
      );
    }
  });

  it('读取失败贴在「重新读取队列」这一块里，不夹在参数与队列之间', async () => {
    const failing: ApprovalClient = {
      list: vi.fn(async () => {
        throw new Error('宿主不可用');
      }),
      submit: vi.fn(async () => decision()),
      decide: vi.fn(async () => decision()),
    };
    render(<ApprovalsPage client={failing} />);

    const read = await screen.findByTestId('approvals-block-read');
    expect(read.textContent ?? '').toMatch(/重新读取队列/);
    // 读失败时没有行可裁决，裁决块整块不出现：空着一张参数表比不画它更误导。
    expect(screen.queryByTestId('approvals-decide-params')).toBeNull();
  });
});
