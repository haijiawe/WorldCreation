/**
 * Behaviour of the narrative panel (JOB-0025, `docs/05` §9.6).
 *
 * The panel is the read half of the prose side channel, so the assertions are
 * about what must never be smoothed over:
 *
 *   1. the text is labelled **模型嗓音（旁路存储），不是世界状态** — prose is not a
 *      world fact and the panel has to say so every time it renders;
 *   2. an empty side channel renders the empty state with no fabricated prose;
 *   3. a row whose `intact` flag is false is marked 可能已被修改 while still being
 *      displayed verbatim (hiding tampered text would be worse than showing it);
 *   4. a failure (missing store, missing world, malformed payload) becomes an
 *      error card with a code, never an empty list.
 *
 * Every test injects a `NarrativeClient`; nothing mocks Tauri and nothing talks
 * to a real IPC bridge. Assertions use `textContent`/`toContain` rather than
 * jest-dom matchers, matching the rest of this suite (`src/test/setup.ts` only
 * registers `cleanup`).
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

/** What the panel asked for; recorded before the fixed answer is returned. */
interface SeenRequest {
  readonly worldId: string;
  readonly tick: number | null;
  readonly limit: number | null;
}

/**
 * A client that answers with one fixed batch, so the panel's render is isolated.
 *
 * The call is recorded *before* the value is returned — and there is no
 * overridable answer after the recording — so an assertion on `seen` cannot
 * observe `undefined` because a later override was consulted first.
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

    // The label is part of the contract (§9.6), not decoration: it must be on
    // screen whenever a row is.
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
    // No tamper marker on an intact row.
    expect(screen.queryByTestId('narrative-tampered-4200-0')).toBeNull();
    expect(screen.queryByTestId('narrative-tampered-banner')).toBeNull();
  });

  it('renders the empty state with no fabricated prose', async () => {
    render(<NarrativePanel client={fixedClient(batch({ rows: [], total: 0 }))} worldId={WORLD_ID} />);

    const empty = await screen.findByTestId('narrative-empty');
    // The empty copy says the side channel has no prose; it must not read like a
    // silent world and must not contain a sample sentence.
    expect(empty.textContent).toContain('旁路库里还没有模型散文');
    expect(empty.textContent).not.toContain('I am simply waiting');
    expect(screen.queryByTestId('narrative-rows')).toBeNull();
    // The label stays: "no prose" is still a statement about model voice.
    expect(screen.getByTestId('narrative-scope-note').textContent).toContain('不是世界状态');
  });

  it('marks a tampered row as possibly modified and still shows the text', async () => {
    const tampered = row({ text: 'The river is high and the camp is gone.', intact: false });
    render(<NarrativePanel client={fixedClient(batch({ rows: [tampered] }))} worldId={WORLD_ID} />);

    const badge = await screen.findByTestId('narrative-tampered-4200-0');
    expect(badge.textContent).toBe('可能已被修改');
    // The sentence is shown as stored: the panel reports the mismatch, it does not
    // rewrite or hide what the file holds.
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
    // The remedy has to name the real knob and its real cap: "raise the limit,
    // max 1000" is the only thing the reader can do from this page.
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
    // Explicitly not the empty state: a broken store must not read as "no prose".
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

    // limit=2 over three rows: two rendered, three counted, and the count is shown
    // as a truncation, not as the store's size.
    expect(await screen.findByTestId('narrative-truncated')).toBeTruthy();
    expect(screen.getByTestId('narrative-total').textContent).toContain('共 3 条');
    expect(screen.queryByTestId('narrative-text-4200-2')).toBeNull();
  });
});

/**
 * No world selected: the panel is mounted per world, so there is no meaningful
 * id-less read here. It says so and sends nothing — it must not fall back to the
 * host's "world on screen", because the page cannot show which world that is.
 */
describe('NarrativePanel / no world selected', () => {
  it('asks for a world instead of querying when worldId is omitted', async () => {
    const seen: SeenRequest[] = [];
    render(<NarrativePanel client={fixedClient(batch(), seen)} />);

    const hint = await screen.findByTestId('narrative-choose-world');
    expect(hint.textContent).toContain('还没有选择世界');
    expect(seen).toHaveLength(0);
    // Not a loading state that never resolves, and not an empty store: both would
    // be claims about a world that is not selected.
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
 * The filter form's local refusal.
 *
 * A negative or non-numeric draft never becomes a request. That is asserted on
 * the client's call count, not on the message alone: a panel that rendered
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
    // A typo must not be dressed up as a backend failure.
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
 * Long prose is the point of the panel, so it is rendered whole.
 *
 * jsdom cannot measure layout, so the wrap itself is a CSS contract asserted by
 * class name (`narrative__text`) while the *content* assertion below is the one
 * that matters: nothing is sliced off the stored sentence.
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
    // The row still carries its scope, so a wrapped sentence stays attributable.
    expect(screen.getByTestId('narrative-total').textContent).toContain('共 1 条');
  });
});