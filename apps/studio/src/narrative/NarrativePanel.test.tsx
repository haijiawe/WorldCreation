/**
 * 叙事面板的行为（JOB-0025，`docs/05` §9.6）。
 *
 * 面板是散文旁路通道的读取端，因此这些断言关注的是
 * 那些绝不能被抹平的东西：
 *
 *   1. the text is labelled **模型嗓音（旁路存储），不是世界状态** — prose is not a
 *      世界事实，面板每次渲染都必须说明这一点；
 *   2. 空的旁路通道渲染空状态，不编造任何散文；
 *   3. a row whose `intact` flag is false is marked 可能已被修改 while still being
 *      displayed verbatim (hiding tampered text would be worse than showing it);
 *   4. 失败（缺 store、缺世界、payload 格式错误）会变成
 *      带错误码的错误卡片，绝不是空列表。
 *
 * 每个测试都注入一个 `NarrativeClient`；没有任何东西 mock Tauri，也没有任何东西与
 * 真实 IPC 桥通信。断言使用 `textContent`/`toContain`，而不是
 * jest-dom matcher，与本套件其余部分保持一致（`src/test/setup.ts` 只
 * 注册 `cleanup`）。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { NarrativeBatch, NarrativeClient, NarrativeRow } from './client';
import { NarrativeDecodeError, createMockNarrativeClient } from './client';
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

/** 面板请求了什么；在固定应答返回之前记录。 */
interface SeenRequest {
  readonly worldId: string;
  readonly tick: number | null;
  readonly limit: number | null;
}

/**
 * 一个始终以同一固定批次作答的客户端，使面板的渲染完全隔离。
 *
 * 调用在返回值*之前*就被记录——而且没有
 * 记录之后可覆盖的答案——因此对 `seen` 的断言不会
 * 因为先查询了后面的覆盖而观察到 `undefined`。
 */
function fixedClient(
  value: NarrativeBatch,
  seen: SeenRequest[] = [],
): NarrativeClient {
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

describe('NarrativePanel / the three required states', () => {
  it('labels the text as model voice from the side channel, not world state', async () => {
    render(<NarrativePanel client={fixedClient(batch())} worldId={WORLD_ID} />);

    // 这个标签是契约的一部分（§9.6），不是装饰：只要有一行存在，
    // 它就必须出现在屏幕上。
    const note = await screen.findByTestId('narrative-scope-note');
    expect(note.textContent).toContain('模型嗓音（旁路存储），不是世界状态');
    expect(screen.getByTestId('panel-narrative').querySelector('h2')?.textContent).toBe(
      '模型嗓音（旁路存储）',
    );
  });

  it('renders the stored sentence verbatim with its tick, sequence and hash', async () => {
    render(<NarrativePanel client={fixedClient(batch())} worldId={WORLD_ID} />);

    const text = await screen.findByTestId('narrative-text-4200-0');
    expect(text.textContent).toBe('I am simply waiting for the hunger to drop.');
    expect(screen.getByTestId('narrative-proposal-4200-0').textContent).toBe(
      'ai-fixture-0000000000000000',
    );
    expect(screen.getByTestId('narrative-hash-4200-0').textContent).toBe(row().text_hash);
    expect(screen.getByTestId('narrative-total').textContent).toContain('共 1 条');
    // 完好行上没有篡改标记。
    expect(screen.queryByTestId('narrative-tampered-4200-0')).toBeNull();
    expect(screen.queryByTestId('narrative-tampered-banner')).toBeNull();
  });

  it('renders the empty state with no fabricated prose', async () => {
    render(<NarrativePanel client={fixedClient(batch({ rows: [], total: 0 }))} worldId={WORLD_ID} />);

    const empty = await screen.findByTestId('narrative-empty');
    // 空状态文案说的是旁路通道里没有散文；它绝不能读起来像一个
    // 沉默的世界，也不能包含示例句子。
    expect(empty.textContent).toContain('旁路库里还没有模型散文');
    expect(empty.textContent).not.toContain('I am simply waiting');
    expect(screen.queryByTestId('narrative-rows')).toBeNull();
    // 标签仍然保留：“没有散文”依然是一句关于模型嗓音的陈述。
    expect(screen.getByTestId('narrative-scope-note').textContent).toContain('不是世界状态');
  });

  it('marks a tampered row as possibly modified and still shows the text', async () => {
    const tampered = row({ text: 'The river is high and the camp is gone.', intact: false });
    render(<NarrativePanel client={fixedClient(batch({ rows: [tampered] }))} worldId={WORLD_ID} />);

    const badge = await screen.findByTestId('narrative-tampered-4200-0');
    expect(badge.textContent).toBe('可能已被修改');
    // 句子按存储原样显示：面板报告不匹配，而不去
    // 改写或隐藏文件里的内容。
    expect(screen.getByTestId('narrative-text-4200-0').textContent).toBe(
      'The river is high and the camp is gone.',
    );
    expect(screen.getByTestId('narrative-tampered-banner').textContent).toContain('1 条');
    expect(screen.getByTestId('narrative-row-4200-0').getAttribute('data-intact')).toBe('false');
  });

  it('shows a truncated page without pretending it is the whole store', async () => {
    const rows = [row({ sequence: 0 }), row({ sequence: 1 })];
    render(
      <NarrativePanel
        client={fixedClient(batch({ rows, total: 3, truncated: true }))}
        worldId={WORLD_ID}
      />,
    );

    const notice = await screen.findByTestId('narrative-truncated');
    expect(notice.textContent).toContain('共 3 条');
    expect(notice.textContent).toContain('前 2 条');
    // 补救说明必须点名真正的旋钮与它的真实上限：“调高 limit，
    // 最多 1000”是读者在这个页面上唯一能做的事。
    expect(notice.textContent).toContain('limit');
    expect(notice.textContent).toContain('1000');
    expect(screen.getByTestId('narrative-total').textContent).toContain('已显示前 2 条');
  });
});

describe('NarrativePanel / failures are never an empty list', () => {
  it('renders a failure card for an unavailable side channel', async () => {
    const client: NarrativeClient = {
      async queryNarrative() {
        throw {
          code: 'INTERNAL',
          message: 'cannot open the narrative side channel narrative.sqlite: file is not a database',
          correlation_id: 'corr-narr-1',
          details: { reason: 'NARRATIVE_STORE_UNAVAILABLE' },
        };
      },
    };
    render(<NarrativePanel client={client} worldId={WORLD_ID} />);

    const card = await screen.findByTestId('narrative-error');
    expect(card.textContent).toContain('模型嗓音（旁路存储）不可用');
    expect(screen.getByTestId('narrative-error-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('narrative-error-correlation').textContent).toBe('corr-narr-1');
    // 明确不是空状态：坏掉的 store 绝不能读成“没有散文”。
    expect(screen.queryByTestId('narrative-empty')).toBeNull();
  });

  it('renders a decode failure instead of guessing at a malformed batch', async () => {
    const client: NarrativeClient = {
      async queryNarrative() {
        throw new NarrativeDecodeError('narrative.rows must be an array (contract §3.2)');
      },
    };
    render(<NarrativePanel client={client} worldId={WORLD_ID} />);

    const card = await screen.findByTestId('narrative-error');
    expect(card.textContent).toContain('叙事数据无法解析');
    expect(screen.queryByTestId('narrative-rows')).toBeNull();
    expect(screen.queryByTestId('narrative-empty')).toBeNull();
  });
});

describe('NarrativePanel / the request it sends', () => {
  it('scopes every read to the given world and omits the tick for a whole-world read', async () => {
    const seen: SeenRequest[] = [];
    render(
      <NarrativePanel client={fixedClient(batch({ rows: [], total: 0 }), seen)} worldId={WORLD_ID} />,
    );

    await screen.findByTestId('narrative-empty');
    await waitFor(() => expect(seen).toHaveLength(1));
    expect(seen[0]).toStrictEqual({ worldId: WORLD_ID, tick: null, limit: null });
  });

  it('reads one tick when a tick is given', async () => {
    const seen: SeenRequest[] = [];
    render(
      <NarrativePanel client={fixedClient(batch({ tick: 7 }), seen)} worldId={WORLD_ID} tick={7} />,
    );

    await screen.findByTestId('narrative-rows');
    await waitFor(() =>
      expect(seen[0]).toStrictEqual({ worldId: WORLD_ID, tick: 7, limit: null }),
    );
  });

  it('uses the mock client end to end, including the limit', async () => {
    const client = createMockNarrativeClient({
      worldId: WORLD_ID,
      rows: [row({ sequence: 0 }), row({ sequence: 1 }), row({ sequence: 2 })],
    });
    render(<NarrativePanel client={client} worldId={WORLD_ID} limit={2} />);

    // 三行上 limit=2：渲染两行、计数三行，且该计数被显示
    // 为截断，而不是当成 store 的大小。
    expect(await screen.findByTestId('narrative-truncated')).toBeTruthy();
    expect(screen.getByTestId('narrative-total').textContent).toContain('共 3 条');
    expect(screen.queryByTestId('narrative-text-4200-2')).toBeNull();
  });
});

/**
 * 未选择世界：面板按世界挂载，因此这里没有有意义的
 * 无 id 读取。它如实说明且不发送任何内容——绝不能回退到
 * 宿主的“屏幕上的世界”，因为页面无法显示那是哪个世界。
 */
describe('NarrativePanel / no world selected', () => {
  it('asks for a world instead of querying when worldId is omitted', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} />);

    const hint = await screen.findByTestId('narrative-choose-world');
    expect(hint.textContent).toContain('还没有选择世界');
    expect(seen).toHaveLength(0);
    // 不是永不结束的加载状态，也不是空 store：两者都会
    // 变成对一个未被选中的世界的断言。
    expect(screen.queryByTestId('narrative-loading')).toBeNull();
    expect(screen.queryByTestId('narrative-empty')).toBeNull();
    expect(screen.queryByTestId('narrative-rows')).toBeNull();
    expect(screen.getByTestId('narrative-scope-note').textContent).toContain('不是世界状态');
  });

  it('treats a blank world id the same way, so it cannot query an empty scope', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId="   " />);

    expect((await screen.findByTestId('narrative-choose-world')).textContent).toContain(
      '还没有选择世界',
    );
    expect(seen).toHaveLength(0);
  });
});

/**
 * 过滤表单的本地拒绝。
 *
 * 负数或非数字的草稿永远不会变成请求。这一点断言在
 * 客户端的调用计数上，而不只是消息上：一个渲染了
 * "limit 无效" *and* fired the request would still look fine to a text assertion.
 */
describe('NarrativePanel / the filter form refuses bad input locally', () => {
  it('refuses a negative limit and does not call the client again', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId={WORLD_ID} />);

    await screen.findByTestId('narrative-rows');
    expect(seen).toHaveLength(1);

    fireEvent.change(screen.getByTestId('narrative-limit-input'), { target: { value: '-5' } });
    fireEvent.click(screen.getByTestId('narrative-apply'));

    const error = await screen.findByTestId('narrative-filter-error');
    expect(error.textContent).toContain('limit');
    expect(error.textContent).toContain('-5');
    expect(seen).toHaveLength(1);
    // 打字错误绝不能被装扮成后端失败。
    expect(screen.queryByTestId('narrative-error')).toBeNull();
  });

  it('refuses a non-numeric tick and does not call the client again', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId={WORLD_ID} />);

    await screen.findByTestId('narrative-rows');
    fireEvent.change(screen.getByTestId('narrative-tick-input'), { target: { value: 'abc' } });
    fireEvent.click(screen.getByTestId('narrative-apply'));

    expect((await screen.findByTestId('narrative-filter-error')).textContent).toContain('tick');
    expect(seen).toHaveLength(1);
  });

  it('refuses a fractional value rather than rounding it to a nearby tick', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId={WORLD_ID} />);

    await screen.findByTestId('narrative-rows');
    fireEvent.change(screen.getByTestId('narrative-tick-input'), { target: { value: '4.5' } });
    fireEvent.click(screen.getByTestId('narrative-apply'));

    expect((await screen.findByTestId('narrative-filter-error')).textContent).toContain('4.5');
    expect(seen).toHaveLength(1);
  });

  it('sends a valid limit and a valid tick once they are submitted', async () => {
    const seen: SeenRequest[] = [];
    render(
      <NarrativePanel
        client={fixedClient(batch(), seen)}
        worldId={WORLD_ID}
      />,
    );

    await screen.findByTestId('narrative-rows');
    fireEvent.change(screen.getByTestId('narrative-tick-input'), { target: { value: '4200' } });
    fireEvent.change(screen.getByTestId('narrative-limit-input'), { target: { value: '2' } });
    fireEvent.click(screen.getByTestId('narrative-apply'));

    await waitFor(() =>
      expect(seen[1]).toStrictEqual({ worldId: WORLD_ID, tick: 4_200, limit: 2 }),
    );
    expect(screen.queryByTestId('narrative-filter-error')).toBeNull();
  });

  it('treats an emptied limit as "no filter" instead of zero rows', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} worldId={WORLD_ID} limit={2} />);

    await screen.findByTestId('narrative-rows');
    expect(seen[0]?.limit).toBe(2);

    fireEvent.change(screen.getByTestId('narrative-limit-input'), { target: { value: '' } });
    fireEvent.click(screen.getByTestId('narrative-apply'));

    await waitFor(() => expect(seen[1]).toStrictEqual({ worldId: WORLD_ID, tick: null, limit: null }));
  });
});

/**
 * 长散文正是面板的用意所在，因此它整段渲染。
 *
 * jsdom 无法测量布局，因此换行本身是按类名断言的 CSS 契约
 * （`narrative__text`），而下面关于*内容*的断言才是
 * 关键：存储的句子不会被截掉任何部分。
 */
describe('NarrativePanel / long prose is not hidden', () => {
  it('renders a multi-sentence row in full, with the wrapping class', async () => {
    const long =
      'The river rose through the night, and by morning the ford was gone. ' +
      'The carts that had crossed at dusk were still on the far bank, their drivers ' +
      'shouting across water that no longer had a bottom anyone trusted. ' +
      'We counted them twice and the number did not change.';
    render(
      <NarrativePanel
        client={fixedClient(batch({ rows: [row({ text: long })] }))}
        worldId={WORLD_ID}
      />,
    );

    const text = await screen.findByTestId('narrative-text-4200-0');
    expect(text.textContent).toBe(long);
    expect(text.className).toContain('narrative__text');
    // 该行仍然带着它的作用域，因此被换行的句子仍可归因。
    expect(screen.getByTestId('narrative-total').textContent).toContain('共 1 条');
  });
});