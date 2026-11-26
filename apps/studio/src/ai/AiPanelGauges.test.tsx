/**
 * AI 面板的仪表区。
 *
 * 这一份盯两件事：
 *  1. 数字不许被 JS 精度改样——`proposals_accepted` 是 u64 十进制字符串，9007199254740993 走到
 *     number 会变成 ...992。文本必须原样，只有占比可以算。
 *  2. 每根条都要带一句「这条量的是什么」。没有可信分母时宁可 0，也不许画出一根看起来像
 *     「快到上限了」的假条。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { AiPanel } from './AiPanel';
import type { AiStatusClient } from './client';
import type { AiStatus } from './status';

function status(overrides: Partial<AiStatus> = {}): AiStatus {
  return {
    enabled: true,
    mode: 'ready',
    queued: 2,
    in_flight: 1,
    proposals_accepted: '10',
    proposals_rejected: '5',
    proposals_expired: '5',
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

/** 六根条的 testid。 */
const METERS = [
  'ai-panel-queued',
  'ai-panel-in-flight',
  'ai-panel-accepted',
  'ai-panel-rejected',
  'ai-panel-expired',
  'ai-panel-dropped',
] as const;

describe('模型状态仪表', () => {
  it('六个计数各自有仪表条与精确数字', async () => {
    render(<AiPanel client={clientOf(status())} />);

    await screen.findByTestId('ai-panel-gauges');
    for (const id of METERS) {
      expect(screen.getByTestId(id)).toBeTruthy();
      expect(screen.getByTestId(`${id}-meter`)).toBeTruthy();
    }

    expect(screen.getByTestId('ai-panel-queued').textContent).toBe('2');
    expect(screen.getByTestId('ai-panel-in-flight').textContent).toBe('1');
    expect(screen.getByTestId('ai-panel-accepted').textContent).toBe('10');
    expect(screen.getByTestId('ai-panel-rejected').textContent).toBe('5');
    expect(screen.getByTestId('ai-panel-expired').textContent).toBe('5');
    expect(screen.getByTestId('ai-panel-dropped').textContent).toBe('0');
  });

  it('条长反映真实占比：10 / (10+5+5) = 50%', async () => {
    render(<AiPanel client={clientOf(status())} />);
    await screen.findByTestId('ai-panel-gauges');

    const accepted = screen.getByTestId('ai-panel-accepted-meter').querySelector('[role="meter"]');
    expect(accepted?.getAttribute('aria-valuenow')).toBe('50');
    expect(accepted?.getAttribute('aria-valuemax')).toBe('100');
    // 条长的来源必须写在条下面，而不是让读者猜。
    expect(screen.getByTestId('ai-panel-accepted-meter').textContent).toContain('分母');
  });

  it('队列条与在飞条共用「在途请求」这个分母', async () => {
    render(<AiPanel client={clientOf(status({ queued: 3, in_flight: 1 }))} />);
    await screen.findByTestId('ai-panel-gauges');

    const queued = screen.getByTestId('ai-panel-queued-meter').querySelector('[role="meter"]');
    const inFlight = screen.getByTestId('ai-panel-in-flight-meter').querySelector('[role="meter"]');
    expect(queued?.getAttribute('aria-valuenow')).toBe('75');
    expect(inFlight?.getAttribute('aria-valuenow')).toBe('25');
    // 分母是契约没给的队列容量，所以必须明说「只表示占比」。
    expect(screen.getByTestId('ai-panel-queued-meter').textContent).toContain('占比');
  });

  it('u64 大数不被浮点改样，占比用 BigInt 算', async () => {
    render(
      <AiPanel
        client={clientOf(
          status({
            proposals_accepted: '9007199254740993',
            proposals_rejected: '1',
            proposals_expired: '1',
          }),
        )}
      />,
    );
    await screen.findByTestId('ai-panel-gauges');

    // 文本原样。
    expect(screen.getByTestId('ai-panel-accepted').textContent).toBe('9007199254740993');
    // 占比接近 100%（四舍五入到 100），而且是有分母算出来的，不是硬编码。
    const accepted = screen.getByTestId('ai-panel-accepted-meter').querySelector('[role="meter"]');
    expect(accepted?.getAttribute('aria-valuenow')).toBe('100');
  });

  it('分母为 0 时条长为 0，不出现 NaN', async () => {
    render(
      <AiPanel
        client={clientOf(
          status({
            queued: 0,
            in_flight: 0,
            proposals_accepted: '0',
            proposals_rejected: '0',
            proposals_expired: '0',
            requests_dropped: '0',
          }),
        )}
      />,
    );
    await screen.findByTestId('ai-panel-gauges');

    for (const id of METERS) {
      const meter = screen.getByTestId(`${id}-meter`).querySelector('[role="meter"]');
      expect(meter?.getAttribute('aria-valuenow')).toBe('0');
      expect(meter?.getAttribute('aria-valuetext')).not.toContain('NaN');
      const fill = meter?.querySelector('.aig__bar-fill') as HTMLElement | null;
      expect(fill?.style.width).toBe('0%');
    }
  });

  it('AI 关闭时连仪表都不画：没有数字可读，就不摆一排 0', async () => {
    render(<AiPanel client={clientOf(status({ enabled: false, mode: 'disabled' }))} />);
    await screen.findByTestId('ai-panel-empty');

    expect(screen.queryByTestId('ai-panel-gauges')).toBeNull();
    expect(screen.queryByTestId('ai-panel-queued')).toBeNull();
  });
});
