/**
 * 样本流的渲染测试。
 *
 * 这个文件回答三个只有渲染才能回答的问题：
 *
 *   1. 打开面板**不会**自己去读宿主（和导出按钮同一纪律）；
 *   2. 没有逐样本读取能力时，界面说“不提供”，而不是给一个点了没反应的按钮；
 *   3. 每一行显示的 tick/角色/质量/脱敏，是不是各自该有的那个来源——真实值、常量占位、还是“宿主
 *      未提供”。
 *
 * 断言一律写 DOM 属性（`disabled`、`getAttribute`、`textContent`），因为本项目的 setup 只注册了
 * `cleanup`，没有 jest-dom 匹配器。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { createStubGrowthClient, type GrowthClient } from './client';
import {
  GROWTH_WORLD_ID,
  emptySampleBatch,
  sampleBatch,
  truncatedSampleBatch,
} from './fixtures';
import { GrowthSampleStream } from './GrowthSampleStream';

/** 用真实 stub 包一层，这样 `readSamples` 的返回值也要过 `parseNarrativeBatch`。 */
function clientWithSamples(batches = [sampleBatch()]) {
  const stubClient = createStubGrowthClient({ samples: batches });
  const client: GrowthClient = {
    export: stubClient.export,
    readSamples: stubClient.readSamples,
  };
  return { client, sampleCalls: stubClient.sampleCalls };
}

/** 一个只有 export、没有 readSamples 的 client：模拟“宿主没这个命令”的今天。 */
function clientWithoutSamples(): GrowthClient {
  const stubClient = createStubGrowthClient({ reports: [] });
  return { export: stubClient.export };
}

describe('GrowthSampleStream / nothing is read until asked', () => {
  it('does not touch the host on mount', () => {
    const harness = clientWithSamples();

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);

    expect(screen.getByTestId('growth-samples-idle')).toBeTruthy();
    // 关键断言：面板出现不等于要读盘。
    expect(harness.sampleCalls).toHaveLength(0);
  });

  it('says the host has no per-sample command instead of offering a dead button', () => {
    render(<GrowthSampleStream client={clientWithoutSamples()} worldId={GROWTH_WORLD_ID} />);

    const note = screen.getByTestId('growth-samples-unavailable').textContent ?? '';
    expect(note).toContain('不提供逐样本读取');
    expect(note).toContain('growth_export');
    expect(note).toContain('lib.rs:203');
    // 没有按钮：一个永远点不出东西的按钮就是假装有这个能力。
    expect(screen.queryByTestId('growth-samples-load')).toBeNull();
    // 但仍然解释数据本来该从哪来。
    expect(screen.getByTestId('growth-samples-scope').textContent).toContain('narrative_query');
  });

  it('disables the read button without a world', () => {
    const harness = clientWithSamples();

    render(<GrowthSampleStream client={harness.client} worldId={null} />);

    expect((screen.getByTestId('growth-samples-load') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByTestId('growth-samples-no-world').textContent).toContain('选中一个世界');
  });
});

describe('GrowthSampleStream / one page, every field labelled with its source', () => {
  it('renders the real tick and text, the constant quality, and the missing subject', async () => {
    const harness = clientWithSamples();

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));

    await waitFor(() => expect(screen.getByTestId('growth-samples-list')).toBeTruthy());

    expect(harness.sampleCalls).toEqual([GROWTH_WORLD_ID]);
    const summary = screen.getByTestId('growth-samples-summary');
    expect(summary.getAttribute('data-read')).toBe('3');
    expect(summary.getAttribute('data-total')).toBe('3');
    expect(summary.getAttribute('data-truncated')).toBe('false');

    // tick 是真的：三条各不相同。
    expect(screen.getByTestId('growth-sample-tick-0').textContent).toContain('3');
    expect(screen.getByTestId('growth-sample-tick-1').textContent).toContain('12');
    expect(screen.getByTestId('growth-sample-tick-2').textContent).toContain('27');

    // 角色：宿主未提供——不是空字符串，也不是猜一个人名。
    expect(screen.getByTestId('growth-sample-subject-0').textContent).toBe('宿主未提供');

    // 质量：0.5 常量占位，并说明它没有信号。
    const quality = screen.getByTestId('growth-sample-quality-0').textContent ?? '';
    expect(quality).toContain('0.5');
    expect(quality).toContain('常量占位');
    expect(quality).toContain('没有质量信号');

    // 脱敏：导出环节 0 条。
    expect(screen.getByTestId('growth-sample-redaction-0').textContent).toBe('0 条（导出不脱敏）');

    // 正文逐字。
    expect(screen.getByTestId('growth-sample-text-1').textContent).toBe('她把那封信读了两遍，没有回。');

    // 哈希对不上的那一行要标出来，而不是静默通过。
    expect(screen.getByTestId('growth-sample-2').getAttribute('data-intact')).toBe('false');
    expect(screen.getByTestId('growth-sample-intact-2').textContent).toContain('对不上');
    expect(screen.getByTestId('growth-sample-intact-0').textContent).toContain('对得上');
  });

  it('says when the page is only a prefix', async () => {
    const harness = clientWithSamples([truncatedSampleBatch()]);

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));

    await waitFor(() => expect(screen.getByTestId('growth-samples-summary')).toBeTruthy());

    expect(screen.getByTestId('growth-samples-summary').getAttribute('data-truncated')).toBe('true');
    expect(screen.getByTestId('growth-samples-summary').textContent).toContain('前缀');
    expect(screen.getByTestId('growth-samples-truncated').textContent).toContain('还有更多行没读进来');
  });

  it('shows an empty page as empty, without calling the archive broken', async () => {
    const harness = clientWithSamples([emptySampleBatch()]);

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));

    await waitFor(() => expect(screen.getByTestId('growth-samples-empty')).toBeTruthy());

    expect(screen.getByTestId('growth-samples-empty').textContent).toContain('空不代表导出坏了');
    expect(screen.queryByTestId('growth-samples-list')).toBeNull();
  });
});

describe('GrowthSampleStream / the quality filter says what it does', () => {
  it('filters the page and explains the scope, the constant, and the empty result', async () => {
    const harness = clientWithSamples();

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));
    await waitFor(() => expect(screen.getByTestId('growth-samples-list')).toBeTruthy());

    // 默认区间含 0.5：三行都在。
    expect(screen.getByTestId('growth-samples-filter-count').textContent).toContain('命中 3 / 3');

    fireEvent.change(screen.getByTestId('growth-samples-min'), { target: { value: '0.6' } });

    // 0.6 以上的区间不含常量 0.5，所以必然为空——而界面必须说明“这不是库里没有好样本”。
    expect(screen.getByTestId('growth-samples-filter-count').textContent).toContain('命中 0 / 3');
    expect(screen.getByTestId('growth-samples-filter-empty')).toBeTruthy();
    const note = screen.getByTestId('growth-samples-filter-note').textContent ?? '';
    expect(note).toContain('只作用于这一页读到的 3 行');
    expect(note).toContain('journal.jsonl');
    expect(note).toContain('crates/app-api/src/growth.rs:83');
    expect(note).toContain('空不等于');
  });

  it('explains an inverted range rather than only showing zero', async () => {
    const harness = clientWithSamples();

    render(<GrowthSampleStream client={harness.client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));
    await waitFor(() => expect(screen.getByTestId('growth-samples-list')).toBeTruthy());

    fireEvent.change(screen.getByTestId('growth-samples-min'), { target: { value: '0.9' } });
    fireEvent.change(screen.getByTestId('growth-samples-max'), { target: { value: '0.1' } });

    expect(screen.getByTestId('growth-samples-filter-note').textContent).toContain('下界 0.9 大于上界 0.1');
    expect(screen.getByTestId('growth-samples-filter-count').textContent).toContain('区间不成立');
  });
});

describe('GrowthSampleStream / a read that fails is a failure, not an empty page', () => {
  it('renders the explained failure and offers a retry', async () => {
    const stubClient = createStubGrowthClient({
      sampleError: { code: 'INTERNAL', message: 'narrative store is unreadable' },
    });
    const client: GrowthClient = { export: stubClient.export, readSamples: stubClient.readSamples };

    render(<GrowthSampleStream client={client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-samples-load'));

    await waitFor(() => expect(screen.getByTestId('growth-samples-error')).toBeTruthy());

    expect(screen.getByTestId('growth-samples-error-title').textContent).toBeTruthy();
    expect(screen.getByTestId('growth-samples-error-recovery').textContent).toBeTruthy();
    // 失败不等于空库：这里不能出现“这一页没有行”。
    expect(screen.queryByTestId('growth-samples-empty')).toBeNull();
    expect(screen.getByTestId('growth-samples-retry')).toBeTruthy();
  });
});
