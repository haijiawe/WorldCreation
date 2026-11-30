/**
 * 批量导出 runner，不带 DOM。
 *
 * 这个文件真正钉住的是：
 *
 *   * **同一时刻只有一次 host 调用**——下面的延迟 client 手工发放
 *     promise，所以“有多少调用在途”是可观测的事实，而不是
 *     对微任务顺序的猜测；
 *   * **失败是一条记录，不是中止**——坏掉那张卡片后面的卡片仍会运行；
 *   * **选择顺序就是报告顺序**——调用方的数组顺序得以保留；
 *   * **每张卡片一个目录**——单一的共享目标行不通，因为
 *     host 拒绝覆盖装有另一张卡片的目录；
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

/** 批量 runner 绝不能触达的每个方法都会大声拒绝。 */
function refuse(name: string): never {
  throw new Error(`runCardBatchExport must not call ${name}`);
}

/**
 * 一个记录调用、然后把它挂到测试会 resolve 的 promise 上的 client。
 *
 * 调用在 promise 创建*之前*就被记录，所以 `calls` 就是
 * host 看到的请求列表，即便它们还没有被应答——与
 * 卡片编辑表单测试所声明的“先记录再委托”规则相同。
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

/** 让所有待处理的微任务（以及其背后的排队 `await`）跑完。 */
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
    // 顺序执行，而不是 `Promise.all`：离开页面的请求恰好只有一个。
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
      // 先 tick 了 B，然后才是 A：报告必须跟随 tick，而不是跟随列表。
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

    // A 导出成功，B 因 Rust 侧在以下情形实际返回的原因被拒绝：
    // 父目录缺失（`ops.rs:175`、`REASON_CARD_DESTINATION_NOT_WRITABLE`）。
    await flush();
    host.resolveNext[0](report(host.calls[0]));
    await flush();
    host.rejectNext[1]({
      message: 'the parent of card destination D:/out/character-B is not an existing directory',
      details: { reason: 'card-destination-not-writable' },
    });
    await flush();
    // C 仍然运行：一次拒绝只是一条记录，不是批次的终点。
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
    // 冻结的原因词以目录的中文行到达读者，
    // 而这个词本身仍可在标题里被 grep 到。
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
    // `created: false` 是 host 的幂等复核，不是无声的成功。
    const entry = outcome.entries[0];
    expect(entry.kind === 'exported' && entry.created).toBe(false);
  });
});
