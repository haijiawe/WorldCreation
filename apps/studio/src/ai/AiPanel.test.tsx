/**
 * Behaviour of the AI sidecar panel (JOB-0005 §4.7) on top of the five-state
 * contract from `docs/07-studio-ui-and-projection.md` §3.
 *
 * Two rules get most of the attention here:
 *
 * 1. HONEST DEGRADATION — an unavailable model is not a spinner and not a sixth
 *    state: the panel shows the ready status plus an explicit
 *    "AI 不可用，世界仍在推进" banner, because the world genuinely keeps ticking.
 *    A number the frozen DTO does not carry is shown as "契约未提供" rather than
 *    invented.
 * 2. ISOLATION — an `ai_status` failure stays inside this panel (its own failure
 *    card), and a failed switch does not even leave the ready state: it rolls
 *    back and shows the code inline. The world page's own panels are asserted to
 *    be untouched in `WorldPage.test.tsx`.
 *
 * Every test injects an `AiStatusClient`; nothing mocks Tauri and nothing talks
 * to a real IPC bridge.
 */
import type { AiStatus } from './status';
import { AiDecodeError } from './status';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { AiPanel } from './AiPanel';
import type { AiStatusClient } from './client';
import type { AiRejectionSource, RejectedProposal } from './rejections';

/** A complete status; tests override only what they are about. */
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
    // The empty state is not a degraded one: nothing is claimed about the model.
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
    // Degraded is a banner over ready, not a sixth state: the counters still show.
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
    // §4.6 has no per-tick request counter: say so instead of inventing one.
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
    // No half-rendered status leaks through.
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

    // Rollback: the panel is still in ready, showing the last known real status.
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

    // The AI panel's own status is untouched by the failed sub-list.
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