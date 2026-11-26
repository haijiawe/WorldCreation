/**
 * 编年史版叙事面板的专项行为（JOB-0025）。
 *
 * `NarrativePanel.test.tsx` 盯的是“三层状态与失败永不伪装成空列表”这类契约；
 * 这里盯的是这次新加的时间轴交互，每一条都对应一个具体的误读风险：
 *
 *   1. 分组顺序：最新的 tick 在上、组内按 sequence 升序——否则读者会把旧事当新事；
 *   2. 「只看 tick N」真的把筛选落到该 tick，而不是只是视觉上的跳转；
 *   3. 「读取前 N 条」立刻重读，输入框跟着同步，不留下矛盾界面；且必须说清
 *      `limit` 截断的是**最早的** N 条——把它写成“最近 N 条”就是在骗读者；
 *   4. 200 默认与 1000 上限常驻：它们决定了“你看到的不是全部”；
 *   5. 每条散文都有完整性徽章（通过也写“校验通过”，不留空白歧义）；
 *   6. 界面明说宿主没有 `kind`/`subject` 字段，所以不显示事件类型、也不猜。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { NarrativeBatch, NarrativeClient, NarrativeRow } from './client';
import { NarrativePanel } from './NarrativePanel';

const WORLD_ID = '72727272727272727272727272727272';

function row(overrides: Partial<NarrativeRow> = {}): NarrativeRow {
  return {
    tick: 4_200,
    sequence: 0,
    proposal_id: 'ai-fixture-0000000000000000',
    text: 'I am simply waiting for the hunger to drop.',
    text_hash: '53bd200eec0e6a1a4d8a63c0a1f43b0e3b9ee3d5c58a0e0bd0c6d0e0aed9ed00',
    intact: true,
    ...overrides,
  };
}

function batch(overrides: Partial<NarrativeBatch> = {}): NarrativeBatch {
  const rows = overrides.rows ?? [row()];
  return {
    world_id: WORLD_ID,
    tick: null,
    rows,
    total: rows.length,
    truncated: false,
    ...overrides,
  };
}

interface SeenRequest {
  readonly worldId: string;
  readonly tick: number | null;
  readonly limit: number | null;
}

/** 固定应答的客户端；请求在返回前记录，断言不会看到 undefined。 */
function fixedClient(value: NarrativeBatch, seen: SeenRequest[] = []): NarrativeClient {
  return {
    async queryNarrative(options = {}) {
      seen.push({
        worldId: options.worldId ?? '',
        tick: options.tick ?? null,
        limit: options.limit ?? null,
      });
      return value;
    },
  };
}

describe('编年史 / 按 tick 分组的时间轴', () => {
  it('把最新的 tick 放在最上面，组内按 sequence 升序', async () => {
    const rows = [
      row({ tick: 100, sequence: 0, text: '较早的一百' }),
      row({ tick: 4_200, sequence: 1, text: '四千二的后一句' }),
      row({ tick: 4_200, sequence: 0, text: '四千二的前一句' }),
      row({ tick: 7, sequence: 0, text: '最早的七' }),
    ];
    render(<NarrativePanel client={fixedClient(batch({ rows }))} worldId={WORLD_ID} />);

    // 三个组，按 tick 降序。
    await screen.findByTestId('chronicle-group-4200');
    const groups = screen.getAllByTestId(/^chronicle-group-/);
    expect(groups.map((group) => group.getAttribute('data-testid'))).toStrictEqual([
      'chronicle-group-4200',
      'chronicle-group-100',
      'chronicle-group-7',
    ]);

    // 左轴写 tick 与这一组的条数。
    expect(screen.getByTestId('chronicle-tick-4200').textContent).toContain('4200');
    expect(screen.getByTestId('chronicle-span-4200').textContent).toContain('2 条');
    expect(screen.getByTestId('chronicle-span-100').textContent).toContain('1 条');

    // 同一 tick 内按 sequence 升序：前一句在 DOM 里必须先出现。
    const group4200 = screen.getByTestId('chronicle-group-4200');
    const text = group4200.textContent ?? '';
    expect(text.indexOf('四千二的前一句')).toBeGreaterThanOrEqual(0);
    expect(text.indexOf('四千二的前一句')).toBeLessThan(text.indexOf('四千二的后一句'));
  });

  it('给每一组一个“只看这个 tick”的按钮，点了就把筛选落到该 tick', async () => {
    const seen: SeenRequest[] = [];
    const rows = [row({ tick: 4_200 }), row({ tick: 100, sequence: 0, text: '别的 tick' })];
    render(<NarrativePanel client={fixedClient(batch({ rows }), seen)} worldId={WORLD_ID} />);

    await screen.findByTestId('chronicle-group-100');
    expect(seen).toHaveLength(1);

    fireEvent.click(screen.getByTestId('chronicle-jump-100'));

    await waitFor(() =>
      expect(seen[1]).toStrictEqual({ worldId: WORLD_ID, tick: 100, limit: null }),
    );
    // 输入框同步，读者能看到自己现在读的是哪个 tick。
    expect((screen.getByTestId('narrative-tick-input') as HTMLInputElement).value).toBe('100');
  });
});

describe('编年史 / 读取前 N 条', () => {
  it('切换“读取前 N 条”立刻按该 limit 重读，输入框同步', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId={WORLD_ID} />);

    await screen.findByTestId('narrative-rows');
    expect(seen[0]).toStrictEqual({ worldId: WORLD_ID, tick: null, limit: null });

    fireEvent.change(screen.getByTestId('narrative-recent-select'), { target: { value: '20' } });

    await waitFor(() => expect(seen[1]).toStrictEqual({ worldId: WORLD_ID, tick: null, limit: 20 }));
    expect((screen.getByTestId('narrative-limit-input') as HTMLInputElement).value).toBe('20');
    // 选回默认就是把 limit 清空，而不是设成 200 这个“魔法数字”。
    fireEvent.change(screen.getByTestId('narrative-recent-select'), { target: { value: 'default' } });
    await waitFor(() => expect(seen[2]).toStrictEqual({ worldId: WORLD_ID, tick: null, limit: null }));
    expect((screen.getByTestId('narrative-limit-input') as HTMLInputElement).value).toBe('');
  });

  it('默认 200 与上限 1000 常驻，空态里也在', async () => {
    render(<NarrativePanel client={fixedClient(batch({ rows: [], total: 0 }))} worldId={WORLD_ID} />);

    const note = await screen.findByTestId('narrative-limit-note');
    expect(note.textContent).toContain('200');
    expect(note.textContent).toContain('1000');
    // 空态本身也要说清“没有散文”与“世界为空”不是一回事。
    const empty = screen.getByTestId('narrative-empty');
    expect(empty.textContent).toContain('世界刚开局');
    expect(screen.getByTestId('narrative-limit-note').textContent).toContain('1000');
  });

  it('明说 limit 截断的是最早的 N 条，界面不把“前 N 条”说成“最近 N 条”', async () => {
    render(<NarrativePanel client={fixedClient(batch())} worldId={WORLD_ID} />);

    // 存储层 ORDER BY tick ASC + 取回后 truncate(limit)：拿到的是最早的 N 条。
    // 界面必须承认这件事，否则读者会以为自己在看最新发生的事。
    const note = await screen.findByTestId('narrative-order-note');
    expect(note.textContent).toContain('最早的');
    expect(note.textContent).toContain('不是最新的');

    // 选择器自己的选项文案也不能出现“最近”，避免和上面的说明自相矛盾。
    const select = screen.getByTestId('narrative-recent-select');
    expect(select.textContent ?? '').not.toContain('最近');
  });
});

describe('编年史 / 完整性徽章与缺字段说明', () => {
  it('每条散文都有一个常驻徽章：通过写“校验通过”，篡改写“可能已被修改”', async () => {
    const rows = [
      row({ tick: 4_200, sequence: 0 }),
      row({ tick: 4_200, sequence: 1, intact: false, text: 'The river is high.' }),
    ];
    render(<NarrativePanel client={fixedClient(batch({ rows }))} worldId={WORLD_ID} />);

    // 通过的那条也必须有徽章：空白会同时意味着“通过”和“忘了校验”。
    const ok = await screen.findByTestId('narrative-integrity-4200-0');
    expect(ok.textContent).toBe('校验通过');
    expect(ok.getAttribute('data-intact')).toBe('true');

    const bad = screen.getByTestId('narrative-integrity-4200-1');
    expect(bad.textContent).toBe('可能已被修改');
    expect(bad.getAttribute('data-intact')).toBe('false');
    // 既有 testid 保留，文案仍然是精确的四个字。
    expect(screen.getByTestId('narrative-tampered-4200-1').textContent).toBe('可能已被修改');
    // 篡改不妨碍显示正文。
    expect(screen.getByTestId('narrative-text-4200-1').textContent).toBe('The river is high.');
  });

  it('明说宿主没有 kind/subject，所以不显示事件类型', async () => {
    render(<NarrativePanel client={fixedClient(batch())} worldId={WORLD_ID} />);

    const note = await screen.findByTestId('narrative-kind-note');
    expect(note.textContent).toContain('不显示事件类型');
    expect(note.textContent).toContain('没有 kind');
    expect(note.textContent).toContain('subject');
    // 不能凭空造一个类型出来：行里只有 tick / sequence / 提案 / 正文 / 哈希。
    const rowText = screen.getByTestId('narrative-row-4200-0').textContent ?? '';
    expect(rowText).not.toContain('事件类型：');
  });

  it('渲染序号，并且序号与 tick 一起定位一行', async () => {
    const rows = [row({ tick: 4_200, sequence: 3 })];
    render(<NarrativePanel client={fixedClient(batch({ rows }))} worldId={WORLD_ID} />);

    expect((await screen.findByTestId('narrative-sequence-4200-3')).textContent).toBe('#3');
    expect(screen.getByTestId('narrative-row-4200-3').getAttribute('data-intact')).toBe('true');
  });
});
