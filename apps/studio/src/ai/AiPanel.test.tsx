/**
 * AI sidecar 面板的行为（JOB-0005 §4.7），建立在
 * `docs/07-studio-ui-and-projection.md` §3 的五状态契约之上。
 *
 * 这里最受关注的是两条规则：
 *
 * 1. 诚实降级——模型不可用既不是转圈，也不是第六种
 *    状态：面板显示就绪状态，外加一条显式的
 *    "AI 不可用，世界仍在推进" banner, because the 世界 genuinely keeps ticking.
 *    A number the frozen DTO does not carry is shown as "契约未提供" rather than
 *    invented.
 * 2. 隔离——`ai_status` 的失败留在这个面板内部（它自己的失败
 *    卡片），而失败的开关甚至不会离开就绪状态：它回
 *    滚，并把 code 就地显示。世界页面自己的面板被断言
 *    在 `WorldPage.test.tsx` 中保持不变。
 *
 * 每个测试都注入 `AiStatusClient`；没有东西 mock Tauri，也没有东西
 * 与真实 IPC 桥通信。
 */
import type { AiStatus } from './status';
import { AiDecodeError } from './status';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { AiPanel } from './AiPanel';
import type { AiStatusClient } from './client';
import type { AiRejectionSource, RejectedProposal } from './rejections';

/** 一份完整的 status；测试只覆盖自己关心的部分。 */
function status(overrides: Partial<AiStatus> = {}): AiStatus {
  return {
    enabled: true,
    mode: 'ready',
    queued: 2,
    in_flight: 1,
    proposals_accepted: '9007199254740993',
    proposals_rejected: '3',
    proposals_expired: '1',
    requests_dropped: '0',
    last_error: null,
    model_id: 'qwen2.5-7b-instruct',
    last_latency_ms: 320,
    ...overrides,
  };
}

function clientOf(current: AiStatus): AiStatusClient {
  return {
    status: async () => current,
    setEnabled: async (enabled: boolean) => ({ ...current, enabled }),
  };
}

interface Deferred<T> {
  readonly promise: Promise<T>;
  readonly resolve: (value: T) => void;
  readonly reject: (reason: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function rejectionSource(items: readonly RejectedProposal[]): AiRejectionSource {
  return { recentRejections: async () => items };
}

function rejected(sequence: string, code: RejectedProposal['code']): RejectedProposal {
  return {
    sequence,
    tick: '500',
    code,
    label: `标签 ${code}`,
    detail: `提案 ${sequence} 被拒绝`,
    subjectId: 'ENTAAAAAAAAAAAAAAAAAAAAAAA',
  };
}

function renderPanel(
  client: AiStatusClient,
  options: { rejections?: AiRejectionSource | null } = {},
) {
  return render(<AiPanel client={client} rejections={options.rejections ?? null} />);
}

describe('AiPanel / five states', () => {
  it('goes from the loading state to ready when ai_status resolves', async () => {
    const pending = deferred<AiStatus>();
    renderPanel({ status: () => pending.promise, setEnabled: async () => status() });

    expect(screen.getByTestId('ai-panel-loading').textContent).toContain('正在读取 AI 状态');

    await act(async () => {
      pending.resolve(status());
    });

    expect((await screen.findByTestId('ai-panel-mode')).textContent).toBe('就绪');
    expect(screen.getByTestId('ai-panel-mode').getAttribute('data-mode')).toBe('ready');
    expect(screen.getByTestId('ai-panel-enabled').textContent).toBe('AI 已启用');
    expect(screen.queryByTestId('ai-panel-loading')).toBeNull();
  });

  it('shows the empty state when AI is switched off, with no fake counters', async () => {
    renderPanel(clientOf(status({ enabled: false, mode: 'disabled' })));

    const empty = await screen.findByTestId('ai-panel-empty');
    expect(empty.textContent).toContain('AI 已关闭');
    expect(screen.getByTestId('ai-panel-toggle').textContent).toBe('启用 AI');
    // 空状态不是降级状态：对模型没有任何断言。
    expect(screen.queryByTestId('ai-panel-degraded-banner')).toBeNull();
    expect(screen.queryByTestId('ai-panel-queued')).toBeNull();
    expect(screen.queryByTestId('ai-panel-rejections-section')).toBeNull();
  });

  it('keeps ready and layers the honest degradation banner when no model is configured', async () => {
    renderPanel(clientOf(status({ mode: 'no_model', model_id: null, last_latency_ms: null })));

    const banner = await screen.findByTestId('ai-panel-degraded-banner');
    expect(banner.textContent).toContain('AI 不可用，世界仍在推进');
    expect(screen.getByTestId('ai-panel-degraded-explanation').textContent).toContain(
      '世界 tick 不会因此停下',
    );
    expect(screen.getByTestId('ai-panel-model-id').textContent).toContain('未配置模型');
    expect(screen.getByTestId('ai-panel-health').textContent).toContain('AI 不可用');
    // 降级是叠在就绪状态上的横幅，不是第六种状态：计数仍会显示。
    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');
    expect(screen.getByTestId('ai-panel-mode').getAttribute('data-mode')).toBe('no_model');
  });

  it('shows the same banner for degraded and failing modes, with the last error', async () => {
    const { unmount } = renderPanel(
      clientOf(status({ mode: 'degraded', last_error: 'connect refused' })),
    );

    expect(await screen.findByTestId('ai-panel-degraded-banner')).toBeTruthy();
    expect(screen.getByTestId('ai-panel-health').textContent).toContain('降级运行');
    expect(screen.getByTestId('ai-panel-degraded-detail').textContent).toContain('connect refused');
    expect(screen.getByTestId('ai-panel-last-error').textContent).toContain('connect refused');
    unmount();

    renderPanel(clientOf(status({ mode: 'failing', last_error: 'provider 500' })));

    expect(await screen.findByTestId('ai-panel-degraded-banner')).toBeTruthy();
    expect(screen.getByTestId('ai-panel-health').textContent).toContain('反复失败');
    expect(screen.getByTestId('ai-panel-mode').className).toContain('badge--dead');
  });

  it('renders the model, queue depth and every frozen counter', async () => {
    renderPanel(clientOf(status()));

    await screen.findByTestId('ai-panel-mode');

    expect(screen.getByTestId('ai-panel-model-id').textContent).toBe('qwen2.5-7b-instruct');
    expect(screen.getByTestId('ai-panel-health').textContent).toBe('正常');
    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');
    expect(screen.getByTestId('ai-panel-in-flight').textContent).toBe('1');
    expect(screen.getByTestId('ai-panel-accepted').textContent).toBe('9007199254740993');
    expect(screen.getByTestId('ai-panel-rejected').textContent).toBe('3');
    expect(screen.getByTestId('ai-panel-expired').textContent).toBe('1');
    expect(screen.getByTestId('ai-panel-dropped').textContent).toBe('0');
    expect(screen.getByTestId('ai-panel-latency').textContent).toBe('320 ms');
    // §4.6 没有逐 tick 请求计数：照实说，而不是编一个。
    expect(screen.getByTestId('ai-panel-tick-requests').textContent).toContain('契约未提供');
    expect(screen.getByTestId('ai-panel-tick-requests-note').textContent).toContain('AiPumpReport');
  });
});

describe('AiPanel / failures', () => {
  it('shows a panel-local error card with the code and recovers on retry', async () => {
    const reject = { code: 'MODEL_UNAVAILABLE', message: 'no model loaded', correlation_id: 'corr-ai-1' };
    const statusSpy = vi
      .fn<() => Promise<AiStatus>>()
      .mockRejectedValueOnce(reject)
      .mockResolvedValueOnce(status({ mode: 'degraded', last_error: 'no model loaded' }));
    renderPanel({ status: statusSpy, setEnabled: async () => status() });

    const failure = await screen.findByTestId('ai-panel-error');
    expect(failure.textContent).toContain('MODEL_UNAVAILABLE');
    expect(screen.getByTestId('ai-panel-error-code').textContent).toBe('MODEL_UNAVAILABLE');
    expect(screen.getByTestId('ai-panel-error-correlation').textContent).toBe('corr-ai-1');
    expect(failure.textContent).toContain('世界仍在推进');

    fireEvent.click(screen.getByTestId('ai-panel-retry'));

    expect(await screen.findByTestId('ai-panel-degraded-banner')).toBeTruthy();
    expect(statusSpy).toHaveBeenCalledTimes(2);
    expect(screen.queryByTestId('ai-panel-error')).toBeNull();
  });

  it('marks a non-retryable failure as not retryable and hides the retry button', async () => {
    renderPanel({
      status: async () => {
        throw { code: 'INVALID_ARGUMENT', message: 'ai_status takes no arguments', correlation_id: 'c' };
      },
      setEnabled: async () => status(),
    });

    await screen.findByTestId('ai-panel-error');
    expect(screen.getByTestId('ai-panel-not-retryable')).toBeTruthy();
    expect(screen.queryByTestId('ai-panel-retry')).toBeNull();
  });

  it('uses the dedicated backpressure state for a BACKPRESSURE status failure', async () => {
    renderPanel({
      status: async () => {
        throw { code: 'BACKPRESSURE', message: 'ai queue full', correlation_id: 'corr-bp' };
      },
      setEnabled: async () => status(),
    });

    const backpressure = await screen.findByTestId('ai-panel-backpressure');
    expect(screen.getByTestId('ai-panel-backpressure-code').textContent).toBe('BACKPRESSURE');
    expect(backpressure.textContent).toContain('负载保护');
    expect(screen.getByTestId('ai-panel-backpressure-retry')).toBeTruthy();
    expect(screen.queryByTestId('ai-panel-error')).toBeNull();
  });

  it('turns an undecodable payload into a structured failure instead of blank fields', async () => {
    renderPanel({
      status: async () => {
        throw new AiDecodeError('ai_status.proposals_accepted must be a u64 decimal string, got number');
      },
      setEnabled: async () => status(),
    });

    const failure = await screen.findByTestId('ai-panel-error');
    expect(failure.textContent).toContain('AI 状态无法解析');
    expect(screen.getByTestId('ai-panel-error-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('ai-panel-not-retryable')).toBeTruthy();
    // 没有半渲染的状态泄漏出来。
    expect(screen.queryByTestId('ai-panel-queued')).toBeNull();
    expect(screen.queryByTestId('ai-panel-mode')).toBeNull();
  });
});

describe('AiPanel / the AI switch', () => {
  it('turns AI on from the empty state and shows the status the backend applied', async () => {
    const setEnabled = vi.fn(async (enabled: boolean) => status({ enabled, mode: enabled ? 'ready' : 'disabled' }));
    renderPanel({ status: async () => status({ enabled: false, mode: 'disabled' }), setEnabled });

    fireEvent.click(await screen.findByTestId('ai-panel-toggle'));

    expect(await screen.findByTestId('ai-panel-mode')).toBeTruthy();
    expect(setEnabled).toHaveBeenCalledWith(true);
    expect(setEnabled).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('ai-panel-enabled').textContent).toBe('AI 已启用');
    expect(screen.getByTestId('ai-panel-toggle').textContent).toBe('关闭 AI');
  });

  it('applies the optimistic value while the switch is in flight, then settles', async () => {
    const pending = deferred<AiStatus>();
    renderPanel({ status: async () => status(), setEnabled: () => pending.promise });

    fireEvent.click(await screen.findByTestId('ai-panel-toggle'));

    await waitFor(() => {
      expect(screen.getByTestId('ai-panel-toggle').getAttribute('data-pending')).toBe('true');
    });
    expect(screen.getByTestId('ai-panel-toggle').textContent).toBe('正在切换…');
    expect((screen.getByTestId('ai-panel-toggle') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId('ai-panel-enabled').textContent).toBe('AI 已关闭');

    await act(async () => {
      pending.resolve(status({ enabled: false, mode: 'disabled' }));
    });

    expect((await screen.findByTestId('ai-panel-empty')).textContent).toContain('AI 已关闭');
    expect(screen.getByTestId('ai-panel-toggle').getAttribute('data-pending')).toBe('false');
  });

  it('rolls back a failed switch, keeps the last true status and shows the error code', async () => {
    const setEnabled = vi.fn(async () => {
      throw { code: 'PERMISSION_DENIED', message: 'capability ai.toggle missing', correlation_id: 'corr-perm' };
    });
    renderPanel({ status: async () => status(), setEnabled });

    fireEvent.click(await screen.findByTestId('ai-panel-toggle'));

    const inline = await screen.findByTestId('ai-panel-toggle-error');
    expect(inline.textContent).toContain('开关失败，已回滚');
    expect(screen.getByTestId('ai-panel-toggle-error-code').textContent).toBe('PERMISSION_DENIED');
    expect(screen.getByTestId('ai-panel-toggle-error-detail').textContent).toContain(
      'capability ai.toggle missing',
    );

    // 回滚：面板仍处于就绪状态，显示最后已知的真实状态。
    expect(screen.queryByTestId('ai-panel-error')).toBeNull();
    expect(screen.getByTestId('ai-panel-mode').textContent).toBe('就绪');
    expect(screen.getByTestId('ai-panel-enabled').textContent).toBe('AI 已启用');
    expect(screen.getByTestId('ai-panel-toggle').textContent).toBe('关闭 AI');
    expect(screen.getByTestId('ai-panel-toggle').getAttribute('data-pending')).toBe('false');
    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');
  });
});

describe('AiPanel / recently rejected proposals', () => {
  it('renders the newest rejections with their rejection codes', async () => {
    const items = [
      rejected('9007', 'proposal.malformed'),
      rejected('9005', 'proposal.unknown_kind'),
      rejected('9002', 'proposal.stale'),
    ];
    renderPanel(clientOf(status()), { rejections: rejectionSource(items) });

    expect(await screen.findByTestId('ai-panel-rejections')).toBeTruthy();
    expect(screen.getByTestId('ai-panel-rejections-heading').textContent).toContain('最近被拒绝的提案');

    expect(screen.getByTestId('ai-rejection-code-9007').textContent).toBe('proposal.malformed');
    expect(screen.getByTestId('ai-rejection-code-9005').textContent).toBe('proposal.unknown_kind');
    expect(screen.getByTestId('ai-rejection-code-9002').textContent).toBe('proposal.stale');
    expect(screen.getByTestId('ai-rejection-detail-9007').textContent).toContain('提案 9007 被拒绝');
    expect(screen.getByTestId('ai-rejection-label-9002').textContent).toContain('标签');
  });

  it('says the list is empty when nothing was rejected, and does not fake a row', async () => {
    renderPanel(clientOf(status()), { rejections: rejectionSource([]) });

    expect(await screen.findByTestId('ai-panel-rejections-empty')).toBeTruthy();
    expect(screen.queryByTestId('ai-panel-rejections')).toBeNull();
  });

  it('degrades only the rejection sub-list when the feed read fails', async () => {
    const source: AiRejectionSource = {
      recentRejections: async () => {
        throw { code: 'BACKPRESSURE', message: 'event feed budget exceeded', correlation_id: 'c' };
      },
    };
    renderPanel(clientOf(status()), { rejections: source });

    await screen.findByTestId('ai-panel-rejections-error');
    expect(screen.getByTestId('ai-panel-rejections-error-code').textContent).toBe('BACKPRESSURE');
    expect(screen.getByTestId('ai-panel-rejections-retry')).toBeTruthy();

    // AI 面板自己的状态不受失败的子列表影响。
    expect(screen.getByTestId('ai-panel-mode').textContent).toBe('就绪');
    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');
    expect(screen.queryByTestId('ai-panel-error')).toBeNull();
  });

  it('shows a loading state for the rejection list while the feed page is pending', async () => {
    const pending = deferred<readonly RejectedProposal[]>();
    renderPanel(clientOf(status()), {
      rejections: { recentRejections: () => pending.promise },
    });

    expect(await screen.findByTestId('ai-panel-rejections-loading')).toBeTruthy();

    await act(async () => {
      pending.resolve([rejected('1', 'proposal.stale')]);
    });

    expect(await screen.findByTestId('ai-rejection-code-1')).toBeTruthy();
  });
});