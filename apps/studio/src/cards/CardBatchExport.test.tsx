/**
 * Batch export through the real card panel.
 *
 * The pure runner is tested beside it (`cardBatchRunner.test.ts`); this file answers
 * the questions only a rendered panel can answer:
 *
 *   * are the boxes in the list, and only on the cards that can be exported?
 *   * does the batch follow the order the user ticked, not the list order?
 *   * is a **partial** batch visibly partial — a warning-coloured summary, an alert
 *     naming the cards that did not go, and no success line?
 *   * are the two local refusals (no selection, no destination) refused *before* the
 *     client is touched?
 *
 * No Tauri bridge and no filesystem: the client is injected, and it records each
 * call before answering it (the record-before-delegate rule from
 * `CardEditForm.test.tsx:80` — a double that delegates first and records second
 * makes every assertion about the arguments see `undefined`).
 *
 * Assertions are written against plain DOM properties (`disabled`, `getAttribute`)
 * rather than jest-dom matchers: this project's `src/test/setup.ts` registers
 * `cleanup` only, so `toBeEnabled`/`toBeDisabled`/`toHaveAttribute` do not exist here.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type {
  CardExportOptions,
  CardsClient,
  CharacterCardReport,
  CharacterCardSummary,
} from './client';
import { CardsPanel } from './CardsPanel';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2';
const HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

const CARD_A = 'A'.repeat(32);
const CARD_B = 'B'.repeat(32);
const CARD_C = 'C'.repeat(32);

function card(cardId: string, name: string, readable = true): CharacterCardSummary {
  return {
    card_id: cardId,
    readable,
    name: readable ? name : null,
    epithet: readable ? '称号' : null,
    created_by: 'manual',
    being_bound: false,
    problem: readable ? null : 'card-json-unreadable',
  };
}

function report(options: CardExportOptions, created = true): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: options.worldId,
    card_id: options.cardId,
    directory: options.destination,
    content_hash: HASH,
    created,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-batch',
  };
}

/**
 * The panel over a host that records every export it is asked for.
 *
 * `failCardId` names one card whose export is refused with the reason the Rust
 * side really returns when the chosen parent is not a directory
 * (`crates/app-api/src/export/cards/ops.rs:175`).
 */
function hostClient(cards: readonly CharacterCardSummary[], failCardId: string | null = null) {
  const calls: CardExportOptions[] = [];
  const client: CardsClient = {
    async listCards() {
      return {
        world_id: WORLD_ID,
        total: cards.length,
        unreadable: cards.filter((entry) => !entry.readable).length,
        cards: [...cards],
        correlation_id: 'studio-batch',
      };
    },
    getCard() {
      throw new Error('the batch test never opens a card detail');
    },
    createCard() {
      throw new Error('the batch test never creates a card');
    },
    importCard() {
      throw new Error('the batch test never imports a card');
    },
    async exportCard(options) {
      // Record first, then answer: the fact under test is "the host saw this
      // request", which stays true even when the host then refuses it.
      calls.push(options);
      if (options.cardId === failCardId) {
        throw {
          message: `the parent of card destination ${options.destination} is not an existing directory`,
          details: { reason: 'card-destination-not-writable' },
        };
      }
      return report(options);
    },
  };
  return { client, calls };
}

async function ready(client: CardsClient) {
  render(<CardsPanel client={client} worldId={WORLD_ID} />);
  await screen.findByTestId('cards-ready');
}

function box(cardId: string): HTMLInputElement {
  return screen.getByTestId(`cards-batch-check-${cardId}`) as HTMLInputElement;
}

function tick(cardId: string) {
  fireEvent.click(box(cardId));
}

function destination(value: string) {
  fireEvent.change(screen.getByTestId('card-batch-destination'), { target: { value } });
}

function submit() {
  fireEvent.click(screen.getByTestId('card-batch-submit'));
}

describe('batch card export', () => {
  it('offers a box on every readable card and none on an unreadable one', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉'), card(CARD_C, '坏卡', false)]);
    await ready(host.client);

    expect(box(CARD_A).disabled).toBe(false);
    expect(box(CARD_B).disabled).toBe(false);
    // The host would have to parse a card file that does not parse: the box is
    // present (the row is not hidden) but refusing.
    expect(box(CARD_C).disabled).toBe(true);
  });

  it('exports each ticked card into its own directory, in ticked order', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉')]);
    await ready(host.client);

    // Ticked B first, then A, so the report order can only be the tick order.
    tick(CARD_B);
    tick(CARD_A);
    destination('D:/backups/cards');
    submit();

    await waitFor(() => {
      expect(host.calls).toHaveLength(2);
    });
    expect(host.calls.map((call) => call.cardId)).toEqual([CARD_B, CARD_A]);
    expect(host.calls.map((call) => call.destination)).toEqual([
      'D:/backups/cards/character-' + CARD_B,
      'D:/backups/cards/character-' + CARD_A,
    ]);

    const summary = await screen.findByTestId('card-batch-summary');
    expect(summary.getAttribute('data-partial')).toBe('false');
    expect(summary.getAttribute('data-exported')).toBe('2');
    expect(summary.textContent).toContain('共 2 张，成功导出 2 张');
    expect(screen.getByTestId('card-batch-success')).toBeTruthy();
    expect(screen.queryByTestId('card-batch-partial')).toBeNull();
  });

  it('renders a partial batch as partial, naming the card that failed and why', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉')], CARD_B);
    await ready(host.client);

    tick(CARD_A);
    tick(CARD_B);
    destination('/tmp/out');
    submit();

    const summary = await screen.findByTestId('card-batch-summary');
    expect(summary.getAttribute('data-partial')).toBe('true');
    expect(summary.getAttribute('data-total')).toBe('2');
    expect(summary.getAttribute('data-exported')).toBe('1');
    expect(summary.getAttribute('data-failed')).toBe('1');
    expect(summary.textContent).toContain('共 2 张，成功导出 1 张，失败 1 张');

    // The alert names exactly which card did not go.
    const alert = screen.getByTestId('card-batch-partial');
    expect(alert.textContent).toContain('贝拉');
    expect(alert.textContent).not.toContain('伊利亚');
    expect(alert.textContent).toContain('不能当作成功');

    // A batch that partially failed must never render like a success.
    expect(screen.queryByTestId('card-batch-success')).toBeNull();

    // The per-card reason is on that card's own row.
    const failedRow = screen.getByTestId(`card-batch-outcome-${CARD_B}`);
    expect(failedRow.getAttribute('data-kind')).toBe('failed');
    expect(failedRow.textContent).toContain('卡片写入目标不可写');
    expect(screen.getByTestId(`card-batch-outcome-${CARD_A}`).getAttribute('data-kind')).toBe(
      'exported',
    );
  });

  it('refuses an empty selection without calling the client at all', async () => {
    const host = hostClient([card(CARD_A, '伊利亚')]);
    await ready(host.client);

    // A destination is filled in, so the refusal cannot be blamed on it.
    destination('D:/backups/cards');
    submit();

    const refusal = await screen.findByTestId('card-batch-refusal');
    expect(refusal.textContent).toContain('还没勾选任何卡片');
    expect(host.calls).toHaveLength(0);
    expect(screen.queryByTestId('card-batch-summary')).toBeNull();
  });

  it('refuses a blank destination without calling the client at all', async () => {
    const host = hostClient([card(CARD_A, '伊利亚')]);
    await ready(host.client);

    tick(CARD_A);
    // Whitespace is not a destination.
    destination('   ');
    submit();

    const refusal = await screen.findByTestId('card-batch-refusal');
    expect(refusal.textContent).toContain('还没填导出到哪儿');
    expect(host.calls).toHaveLength(0);
    expect(screen.queryByTestId('card-batch-summary')).toBeNull();
  });

  it('drops the old report when the selection changes, instead of leaving a stale count', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉')]);
    await ready(host.client);

    tick(CARD_A);
    destination('/tmp/out');
    submit();
    await screen.findByTestId('card-batch-summary');

    tick(CARD_B);
    // The summary described one card; with two ticked it would be a lie about what
    // the next click does, so it goes away until the batch runs again.
    expect(screen.queryByTestId('card-batch-summary')).toBeNull();
  });
});

describe('batch card export / 多选：全选与清空', () => {
  it('selects only the readable cards, and says so next to the buttons', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉'), card(CARD_C, '坏卡', false)]);
    await ready(host.client);

    // 标签明确写出“可读”的张数，读者不用自己数：总共 3 张，其中 2 张读得出来。
    const selectAll = screen.getByTestId('card-batch-select-all') as HTMLButtonElement;
    expect(selectAll.textContent).toContain('可读卡');
    expect(selectAll.textContent).toContain('2');

    fireEvent.click(selectAll);

    expect(box(CARD_A).checked).toBe(true);
    expect(box(CARD_B).checked).toBe(true);
    // 读不出来的卡不被勾上：后端会拒绝它，勾上只会多一条必然的失败。
    expect(box(CARD_C).checked).toBe(false);
    expect(screen.getByTestId('card-batch-count').textContent).toContain('已选 2 张');
    expect(screen.getByTestId('card-batch-selection-note').textContent).toContain('读不出来的卡');
  });

  it('clears every box, and the export then refuses an empty selection', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉')]);
    await ready(host.client);

    fireEvent.click(screen.getByTestId('card-batch-select-all'));
    expect(box(CARD_A).checked).toBe(true);

    fireEvent.click(screen.getByTestId('card-batch-clear'));

    expect(box(CARD_A).checked).toBe(false);
    expect(box(CARD_B).checked).toBe(false);
    // 清空之后按钮自己禁用：没有可清的东西时不该还能点。
    expect((screen.getByTestId('card-batch-clear') as HTMLButtonElement).disabled).toBe(true);

    destination('D:/backups/cards');
    submit();
    const refusal = await screen.findByTestId('card-batch-refusal');
    expect(refusal.textContent).toContain('还没勾选任何卡片');
    expect(host.calls).toHaveLength(0);
  });

  it('renders an all-selected batch as partial when one card is refused, with its own reason', async () => {
    const host = hostClient([card(CARD_A, '伊利亚'), card(CARD_B, '贝拉')], CARD_B);
    await ready(host.client);

    // 一次点全选，而不是逐个勾：走的是多选这条路。
    fireEvent.click(screen.getByTestId('card-batch-select-all'));
    destination('D:/backups/cards');
    submit();

    const summary = await screen.findByTestId('card-batch-summary');
    expect(summary.getAttribute('data-partial')).toBe('true');
    expect(summary.getAttribute('data-total')).toBe('2');
    expect(summary.getAttribute('data-exported')).toBe('1');
    expect(summary.getAttribute('data-failed')).toBe('1');

    // 全选不等于全成功：失败的那张必须在 alert 里点名，并带自己的原因。
    const alert = screen.getByTestId('card-batch-partial');
    expect(alert.textContent).toContain('贝拉');
    expect(alert.textContent).not.toContain('伊利亚');
    expect(alert.textContent).toContain('不能当作成功');
    expect(screen.queryByTestId('card-batch-success')).toBeNull();

    const failedRow = screen.getByTestId(`card-batch-outcome-${CARD_B}`);
    expect(failedRow.getAttribute('data-kind')).toBe('failed');
    expect(failedRow.textContent).toContain('卡片写入目标不可写');
    expect(screen.getByTestId(`card-batch-outcome-${CARD_A}`).getAttribute('data-kind')).toBe(
      'exported',
    );
  });

  it('disables 全选 when nothing is readable, instead of selecting nothing silently', async () => {
    const host = hostClient([card(CARD_C, '坏卡', false)]);
    await ready(host.client);

    expect((screen.getByTestId('card-batch-select-all') as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByTestId('card-batch-clear') as HTMLButtonElement).disabled).toBe(true);
  });
});
