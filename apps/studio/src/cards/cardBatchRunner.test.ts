/**
 * The batch-export runner, without a DOM.
 *
 * What this file is really pinning:
 *
 *   * **one host call at a time** — the deferred client below hands out promises by
 *     hand, so "how many calls are in flight" is an observable fact rather than a
 *     guess about microtask ordering;
 *   * **a failure is an entry, not an abort** — the cards behind a broken one still run;
 *   * **selection order is report order** — the caller's array order is preserved;
 *   * **one directory per card** — a single shared destination cannot work, because
 *     the host refuses to overwrite a directory holding a different card
 *     (`crates/app-api/src/export/cards/artifact.rs:505`).
 */
import { describe, expect, it } from 'vitest';

import type {
  CardExportOptions,
  CardsClient,
  CharacterCardReport,
  CharacterCardSummary,
} from './client';
import {
  CARD_DIRECTORY_PREFIX,
  batchSummaryText,
  exportDirectoryFor,
  failedCardLabels,
  runCardBatchExport,
} from './cardBatchRunner';

const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
const HASH = '0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0';

function card(cardId: string, name: string | null = `卡${cardId}`): CharacterCardSummary {
  return {
    card_id: cardId,
    readable: true,
    name,
    epithet: null,
    created_by: 'manual',
    being_bound: false,
    problem: null,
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

/** Every method the batch runner must never reach refuses loudly. */
function refuse(name: string): never {
  throw new Error(`runCardBatchExport must not call ${name}`);
}

/**
 * A client that records the call and then parks it on a promise the test resolves.
 *
 * The call is recorded *before* the promise is created, so `calls` is the list of
 * requests the host saw even while they are still unanswered — the same
 * record-before-delegate rule the card edit form's tests state.
 */
function deferredClient() {
  const calls: CardExportOptions[] = [];
  const resolveNext: Array<(value: CharacterCardReport) => void> = [];
  const rejectNext: Array<(reason: unknown) => void> = [];

  const client: CardsClient = {
    listCards: () => refuse('listCards'),
    getCard: () => refuse('getCard'),
    createCard: () => refuse('createCard'),
    importCard: () => refuse('importCard'),
    exportCard(options) {
      calls.push(options);
      return new Promise<CharacterCardReport>((resolve, reject) => {
        resolveNext.push(resolve);
        rejectNext.push(reject);
      });
    },
  };

  return { client, calls, resolveNext, rejectNext };
}

/** Let every pending microtask (and the queued `await`s behind it) run. */
function flush(): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, 0);
  });
}

describe('exportDirectoryFor', () => {
  it('puts each card in its own character-<id> directory', () => {
    expect(CARD_DIRECTORY_PREFIX).toBe('character-');
    expect(exportDirectoryFor('/tmp/out', 'AAAA')).toBe('/tmp/out/character-AAAA');
    expect(exportDirectoryFor('D:\\out', 'AAAA')).toBe('D:\\out\\character-AAAA');
  });

  it('trims a trailing separator instead of doubling it', () => {
    expect(exportDirectoryFor('/tmp/out/', 'AAAA')).toBe('/tmp/out/character-AAAA');
    expect(exportDirectoryFor('D:\\out\\', 'AAAA')).toBe('D:\\out\\character-AAAA');
  });

  it('keeps a root slash intact', () => {
    expect(exportDirectoryFor('/', 'AAAA')).toBe('/character-AAAA');
  });
});

describe('runCardBatchExport', () => {
  it('waits for one card before starting the next', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      destination: 'D:/out',
      cards: [card('A'), card('B'), card('C')],
    });

    await flush();
    // Sequential, not `Promise.all`: exactly one request has left the page.
    expect(host.calls.map((call) => call.cardId)).toEqual(['A']);

    host.resolveNext[0](report(host.calls[0]));
    await flush();
    expect(host.calls.map((call) => call.cardId)).toEqual(['A', 'B']);
    expect(host.resolveNext).toHaveLength(2);

    host.resolveNext[1](report(host.calls[1]));
    await flush();
    expect(host.calls.map((call) => call.cardId)).toEqual(['A', 'B', 'C']);

    host.resolveNext[2](report(host.calls[2]));
    const outcome = await running;
    expect(outcome.exported).toBe(3);
    expect(outcome.failed).toBe(0);
  });

  it('gives every card its own directory under the chosen root', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      destination: 'D:/backups/cards',
      cards: [card('A'), card('B')],
    });

    await flush();
    host.resolveNext[0](report(host.calls[0]));
    await flush();
    host.resolveNext[1](report(host.calls[1]));
    await running;

    expect(host.calls.map((call) => call.destination)).toEqual([
      'D:/backups/cards/character-A',
      'D:/backups/cards/character-B',
    ]);
  });

  it('keeps the selection order even when the cards are listed in another order', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      // Ticked B first, then A: the report must follow the ticks, not the list.
      cards: [card('B'), card('A')],
      destination: '/tmp/out',
    });

    await flush();
    host.resolveNext[0](report(host.calls[0]));
    await flush();
    host.resolveNext[1](report(host.calls[1]));
    const outcome = await running;

    expect(host.calls.map((call) => call.cardId)).toEqual(['B', 'A']);
    expect(outcome.entries.map((entry) => entry.cardId)).toEqual(['B', 'A']);
  });

  it('does not abort the rest when one card is refused', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      destination: 'D:/out',
      cards: [card('A'), card('B'), card('C')],
    });

    // A exported, B refused for the reason the Rust side actually returns when the
    // parent directory is missing (`ops.rs:175`, `REASON_CARD_DESTINATION_NOT_WRITABLE`).
    await flush();
    host.resolveNext[0](report(host.calls[0]));
    await flush();
    host.rejectNext[1]({
      message: 'the parent of card destination D:/out/character-B is not an existing directory',
      details: { reason: 'card-destination-not-writable' },
    });
    await flush();
    // C still runs: a refusal is one entry, not the end of the batch.
    expect(host.calls.map((call) => call.cardId)).toEqual(['A', 'B', 'C']);

    host.resolveNext[2](report(host.calls[2]));
    const outcome = await running;

    expect(outcome.total).toBe(3);
    expect(outcome.exported).toBe(2);
    expect(outcome.failed).toBe(1);
    expect(outcome.entries.map((entry) => entry.kind)).toEqual([
      'exported',
      'failed',
      'exported',
    ]);

    const failed = outcome.entries[1];
    if (failed.kind !== 'failed') {
      throw new Error('the second entry must be the failure');
    }
    expect(failed.cardId).toBe('B');
    // The frozen reason word reaches the reader as the catalog's Chinese line, and
    // the word itself stays greppable in the title.
    expect(failed.failure.explanation).toBe('卡片写入目标不可写');
    expect(failed.failure.title).toContain('card-destination-not-writable');
  });

  it('summarises a partial batch as a partial batch', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      destination: '/tmp/out',
      cards: [card('A', '伊利亚'), card('B', '贝拉')],
    });

    await flush();
    host.rejectNext[0]({ message: 'nope', details: { reason: 'card-destination-not-writable' } });
    await flush();
    host.resolveNext[1](report(host.calls[1]));
    const outcome = await running;

    expect(batchSummaryText(outcome)).toBe('共 2 张，成功导出 1 张，失败 1 张。');
    expect(failedCardLabels(outcome)).toEqual(['伊利亚']);
  });

  it('says a whole batch succeeded only when nothing failed', async () => {
    const host = deferredClient();
    const running = runCardBatchExport({
      client: host.client,
      worldId: WORLD_ID,
      destination: '/tmp/out',
      cards: [card('A')],
    });

    await flush();
    host.resolveNext[0](report(host.calls[0], false));
    const outcome = await running;

    expect(batchSummaryText(outcome)).toBe('共 1 张，成功导出 1 张。');
    expect(failedCardLabels(outcome)).toEqual([]);
    // `created: false` is the host's idempotent re-verification, not a silent success.
    const entry = outcome.entries[0];
    expect(entry.kind === 'exported' && entry.created).toBe(false);
  });
});
