/**
 * 推进控件的面板测试。
 *
 * 重心在于区分三种情况：完整推进、
 * 被截止时间截断的推进、以及拒绝。三种都以同一次按钮按下收尾，而把
 * 任意两者混为一谈都会导致特定的坏结果：
 *
 *   * 把被截断的推进称作“完成”，夸大了实际发生的事；
 *   * 把它称作“失败”，会招来一次重试，让世界又往前走一步；
 *   * 把拒绝称作“部分完成”，等于声称世界动了，而它并没有。
 *
 * 每个结果都带自己的 `data-verdict`，因此这些断言指的是所讲述的那个故事，
 * 而不是去匹配中文散文。
 *
 * 这里从不期待挂载即推进：该命令会写入世界，因此它绝不能因为
 * 一个面板出现在屏幕上就运行。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import {
  ADVANCE_MAX_TICKS,
  createStubAdvanceClient,
  type AdvanceClient,
  type AdvanceReport,
} from './client';
import {
  ADVANCE_WORLD_ID,
  advanceReport,
  advanceReportPartial,
} from './fixtures';
import { AdvanceControl } from './AdvanceControl';

/** 在 stub 之上加记录的客户端，使应答与调用日志都可用。 */
function stub(reports: readonly AdvanceReport[], error?: unknown) {
  const stubClient = createStubAdvanceClient({ reports, error });
  const client: AdvanceClient = {
    advance: vi.fn(stubClient.advance),
  };
  return { client, calls: stubClient.calls, advanceSpy: vi.mocked(client.advance) };
}

/** 渲染面板，按下一个步进按钮，并返回可供断言的 harness。 */
function advanceOnce(
  reports: readonly AdvanceReport[],
  step: number,
  options: { error?: unknown; onAdvanced?: (tick: string) => void } = {},
) {
  const harness = stub(reports, options.error);
  const onAdvanced = options.onAdvanced ?? vi.fn();
  render(
    <AdvanceControl
      client={harness.client}
      worldId={ADVANCE_WORLD_ID}
      onAdvanced={onAdvanced}
    />,
  );
  fireEvent.click(screen.getByTestId(`advance-${step}`));
  return { ...harness, onAdvanced };
}

describe('AdvanceControl / it writes, so it waits for a click', () => {
  it('does nothing on mount and says so', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={ADVANCE_WORLD_ID} />);

    expect(screen.getByTestId('advance-idle')).toBeTruthy();
    expect(screen.getByTestId('advance-not-reading').textContent).toContain('推进不是查询');
    // 决定性的断言：挂载面板绝不能推进世界。
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });

  it('offers exactly the four steps, the largest equal to the host cap', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={ADVANCE_WORLD_ID} />);

    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(false);
    }
    // 提供超过上限的按钮会产生一个用户本可避免的拒绝。
    expect(screen.getByTestId('advance-cap').textContent).toContain(String(ADVANCE_MAX_TICKS));
  });

  it('disables every step without a world instead of guessing which world to advance', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={null} />);

    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(true);
    }
    expect(screen.getByTestId('advance-no-world')).toBeTruthy();
    fireEvent.click(screen.getByTestId('advance-10'));
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / what a completed advance reports', () => {
  it('sends the pressed step and reports the new tick, then hands it to onAdvanced', async () => {
    const onAdvanced = vi.fn();
    // 请求十 tick、报告十 tick：这是“完成”一词唯一诚实的场景。
    const harness = advanceOnce([advanceReport({ from_tick: '32', to_tick: '42' })], 10, {
      onAdvanced,
    });

    // 面板请求的是被按下的那个步进，而不是最终跑掉的 tick 数。
    expect(harness.calls).toEqual([{ worldId: ADVANCE_WORLD_ID, ticks: 10 }]);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    const report = screen.getByTestId('advance-report');
    expect(report.getAttribute('data-verdict')).toBe('complete');
    expect(screen.getByTestId('advance-to-tick').textContent).toBe('42');
    expect(onAdvanced).toHaveBeenCalledWith('42');
  });

  it('does not call onAdvanced when the advance is refused', async () => {
    const onAdvanced = vi.fn();
    advanceOnce([advanceReport()], 100, {
      error: {
        code: 'INVALID_ARGUMENT',
        message: 'no world is open',
        correlation_id: 'corr-x',
        details: { reason: 'advance_too_many_ticks', max_ticks: 1000, requested_ticks: 5000 },
      },
      onAdvanced,
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    // 在失败时触发回调会把一个从未存在过的 tick 交给调用方。
    expect(onAdvanced).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / a truncated advance is neither done nor failed', () => {
  it('says how much actually ran when the host stopped at its deadline', async () => {
    advanceOnce([advanceReportPartial()], 1000);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    const report = screen.getByTestId('advance-report');
    // 这是二分的 完成/失败 模型无法表达的那一个判定。
    expect(report.getAttribute('data-verdict')).toBe('partial');
    expect(screen.getByTestId('advance-ran').textContent).toBe('61 / 1000 tick');
    expect(screen.getByTestId('advance-from-tick').textContent).toBe('100');
    expect(screen.getByTestId('advance-to-tick').textContent).toBe('161');
    // 这是成功：已提交的 tick 都已保存，所以它不是错误卡片。
    expect(screen.queryByTestId('advance-error')).toBeNull();
  });

  it('calls a full advance complete even when the world started at a high tick', async () => {
    advanceOnce([advanceReport({ from_tick: '900', to_tick: '1000' })], 100);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-report').getAttribute('data-verdict')).toBe('complete');
  });

  it('refuses to call a same-tick report complete: the clock did not move', async () => {
    // 宿主对常规请求不会产生这种情况，但面板不能把它遮掩过去。
    advanceOnce([advanceReport({ from_tick: '7', to_tick: '7', events: 0 })], 10);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-report').getAttribute('data-verdict')).toBe('nothing');
  });
});

describe('AdvanceControl / failures show the reason word', () => {
  it('shows the reason word, the code and the correlation id of a refusal', async () => {
    advanceOnce([advanceReport()], 1000, {
      error: {
        code: 'INVALID_ARGUMENT',
        message: 'advance_world accepts at most 1000 ticks per call, but 5000 were requested',
        correlation_id: 'corr-9',
        details: { reason: 'advance_too_many_ticks', max_ticks: 1000, requested_ticks: 5000 },
      },
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    const card = screen.getByTestId('advance-error');
    expect(card.getAttribute('data-verdict')).toBe('failed');
    expect(card.getAttribute('data-reason')).toBe('advance_too_many_ticks');
    expect(card.getAttribute('data-code')).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('advance-failure-reason').textContent).toContain(
      'advance_too_many_ticks',
    );
    expect(screen.getByTestId('advance-failure-correlation').textContent).toContain('corr-9');
  });

  it('says the host gave no reason when it gave none', async () => {
    advanceOnce([advanceReport()], 10, {
      error: {
        code: 'INTERNAL',
        message: 'the world advanced to tick 61 but the save failed: disk full',
        correlation_id: 'corr-10',
      },
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-error').getAttribute('data-reason')).toBe('');
    expect(screen.getByTestId('advance-failure-reason').textContent).toContain('没有给出 reason');
    expect(screen.getByTestId('advance-failure-detail').textContent).toContain('save failed');
  });

  it('shows the local reason when the client refuses before sending', async () => {
    const harness = stub([advanceReport()]);
    const client: AdvanceClient = {
      advance: vi.fn(async () => {
        throw new Error('the world session did not answer within 30000 ms');
      }),
    };
    render(<AdvanceControl client={client} worldId={ADVANCE_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('advance-1'));

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    // 超时不会从目录搜索里带出错误码，只有宿主的消息。
    expect(screen.getByTestId('advance-failure-detail').textContent).toContain('did not answer');
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / one advance at a time', () => {
  it('disables every step while an advance is in flight', async () => {
    // 用一个 holder 而不是裸 `let`：赋值发生在 promise 执行器内部，因此
    // 控制流分析看不到它，并会在调用点把该变量推断成 `never`。
    const gate: { release: ((report: AdvanceReport) => void) | null } = { release: null };
    const pending = new Promise<AdvanceReport>((resolve) => {
      gate.release = resolve;
    });
    const client: AdvanceClient = { advance: vi.fn(() => pending) };

    render(<AdvanceControl client={client} worldId={ADVANCE_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('advance-100'));

    expect(await screen.findByTestId('advance-busy')).toBeTruthy();
    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(true);
    }
    // 忙碌时再次点击绝不能排入第二次写入。
    fireEvent.click(screen.getByTestId('advance-1'));
    expect(vi.mocked(client.advance)).toHaveBeenCalledTimes(1);

    gate.release?.(advanceReport());

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
  });
});
