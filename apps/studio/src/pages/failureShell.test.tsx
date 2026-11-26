/**
 * 错误态只有一套外壳（视觉验收 P8 的回归测试）。
 *
 * 验收结论是「同一个错误两副面孔」：投影面板用 `.state-card`（1px 实线 + 3px 左色条，
 * 但没有底色、没有阴影），共享 `theme/ErrorState` 用 `.ds-state`（多一块面板底色与
 * 一级阴影），世界状态视图又自己拼了第三张。合并后所有面板错误都走这里的 `FailureCard`。
 *
 * 这里钉住两件事：
 *
 * 1. 失败卡的三条语气分支（可重试 / 不可重试 / 陈旧）行为不变——合并外壳不能顺带
 *    改了「给不给按钮」这种交互语义；
 * 2. 世界状态视图的错误态确实落在同一张卡上，且它的 test-id 与合并前逐字一致。
 *
 * 两条调用都不新增数据请求：状态视图的 client 是注入的替身。
 */
import { ErrorCode } from '@worldcreation/contracts';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { ProjectionFailure } from '../projection/errors';
import { StateViewPanel } from '../state/StateViewPanel';
import type { StateViewClient } from '../state/client';
import { FailureCard } from './panelStates';

/** 一条完整的投影失败：所有必填字段都给值，避免用例之间互相补齐。 */
function failureOf(kind: ProjectionFailure['kind'], retryable: boolean): ProjectionFailure {
  return {
    kind,
    code: ErrorCode.Internal,
    detail: 'host said boom',
    title: '投影读不出来',
    explanation: '宿主在处理这次查询时失败了，页面上没有可用数据。',
    recovery: '重试一次；如果仍然失败，把 correlation id 发给宿主。',
    retryable,
    correlationId: 'corr-abc-001',
  };
}

describe('FailureCard 的三条语气分支', () => {
  it('可重试：危险色外壳 + alert，给重试按钮', () => {
    const onReload = vi.fn();
    render(<FailureCard panel="probe" failure={failureOf('retryable', true)} onReload={onReload} />);

    const card = screen.getByTestId('probe-error');
    expect(card.className).toBe('state-card state-card--danger');
    expect(card.getAttribute('role')).toBe('alert');
    expect(card.getAttribute('data-kind')).toBe('retryable');

    expect(screen.getByTestId('probe-error-title').textContent).toContain('投影读不出来');
    expect(screen.getByTestId('probe-error-explanation').textContent).not.toBe('');
    expect(screen.getByTestId('probe-error-recovery').textContent).not.toBe('');
    expect(screen.getByTestId('probe-error-code').textContent).toBe(ErrorCode.Internal);
    expect(screen.getByTestId('probe-error-correlation').textContent).toBe('corr-abc-001');

    fireEvent.click(screen.getByTestId('probe-retry'));
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('probe-not-retryable')).toBeNull();
  });

  it('不可重试：不给按钮，只给一句说明，也不渲染空的 correlation 行', () => {
    const onReload = vi.fn();
    const failure: ProjectionFailure = { ...failureOf('not_retryable', false), correlationId: '' };
    render(<FailureCard panel="probe" failure={failure} onReload={onReload} />);

    expect(screen.getByTestId('probe-error').getAttribute('role')).toBe('alert');
    expect(screen.getByTestId('probe-not-retryable').textContent).toContain('不可重试');
    expect(screen.queryByTestId('probe-retry')).toBeNull();
    expect(screen.queryByTestId('probe-error-correlation')).toBeNull();
    expect(onReload).not.toHaveBeenCalled();
  });

  it('陈旧：告警色外壳 + status，给刷新按钮而不是重试', () => {
    const onReload = vi.fn();
    render(<FailureCard panel="probe" failure={failureOf('stale', false)} onReload={onReload} />);

    const card = screen.getByTestId('probe-stale');
    expect(card.className).toBe('state-card state-card--warn');
    expect(card.getAttribute('role')).toBe('status');
    expect(screen.queryByTestId('probe-error')).toBeNull();

    fireEvent.click(screen.getByTestId('probe-refresh'));
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('probe-retry')).toBeNull();
  });

  it('alwaysOfferRetry：不可重试也给按钮（世界状态视图按层重试的既有行为）', () => {
    const onReload = vi.fn();
    render(
      <FailureCard
        panel="probe"
        failure={failureOf('not_retryable', false)}
        alwaysOfferRetry
        onReload={onReload}
      />,
    );

    fireEvent.click(screen.getByTestId('probe-retry'));
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('probe-not-retryable')).toBeNull();
  });

  it('reason 是可选原文：给了才渲染，且不占用稳定码的位置', () => {
    render(
      <FailureCard
        panel="probe"
        failure={{ ...failureOf('retryable', true), reason: 'unknown layer "weather"' }}
        onReload={() => undefined}
      />,
    );

    expect(screen.getByTestId('probe-error-code').textContent).toBe(ErrorCode.Internal);
    expect(screen.getByTestId('probe-error-reason').textContent).toBe('unknown layer "weather"');
  });
});

describe('世界状态视图的错误态走同一张卡', () => {
  it('用 .state-card 外壳渲染，且 test-id 与合并前一致', async () => {
    const view = vi.fn(async () => {
      throw { code: 'BACKPRESSURE', message: 'busy' };
    });
    const client = { view } as unknown as StateViewClient;

    render(<StateViewPanel client={client} worldId="world-1" />);

    const card = await screen.findByTestId('state-view-error');
    // 不再有第三套外壳：这里既不是 .state-panel__status--error，也不该是别的类名。
    expect(card.className).toBe('state-card state-card--danger');
    expect(card.getAttribute('role')).toBe('alert');
    expect(screen.getByTestId('state-view-error-title').textContent).toContain('模拟正忙');
    expect(screen.getByTestId('state-view-error-code').textContent).toBe('BACKPRESSURE');
    // 按层重试的代价与首读相同，所以这个面板一直给按钮（alwaysOfferRetry）。
    expect(screen.getByTestId('state-view-retry').textContent).toContain('重试');
    expect(view).toHaveBeenCalledTimes(1);
  });
});