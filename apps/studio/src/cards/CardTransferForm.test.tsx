/**
 * 从卡片面板导出与导入卡片（JOB-0053）：CAP-079 缺少的入口。
 *
 * 面板已经知道哪张卡片被选中，所以导出按钮该在这里而不是在
 * 世界迁移面板——在一个已经在跟踪选中项的列表旁边再加一个「card id」字段，
 * 会让同一个答案有两个来源。
 *
 * 这些分支钉住面板自己负责的部分：参数（已裁剪、来自选中项，而不是被
 * 手工输入两次），导入成功后会重新读取列表，以及拒绝会被上报而不是
 * 被吞掉。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { CardTransferForm } from './CardTransferForm';
import type { CardsClient, CharacterCardReport } from './client';

const WORLD_ID = 'A'.repeat(26);
const CARD_ID = 'B'.repeat(32);

function report(overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character-card',
    world_id: WORLD_ID,
    card_id: CARD_ID,
    directory: 'cards/character-BBBB',
    content_hash: 'c'.repeat(64),
    created: false,
    being_bound: false,
    warnings: [],
    correlation_id: 'studio-0053',
    ...overrides,
  };
}

function client(overrides: Partial<CardsClient> = {}) {
  const calls: { export?: unknown; import?: unknown } = {};
  const base: CardsClient = {
    async listCards() {
      throw new Error('not used');
    },
    async getCard() {
      throw new Error('not used');
    },
    async createCard() {
      throw new Error('not used');
    },
    async exportCard(options) {
      calls.export = options;
      return overrides.exportCard ? overrides.exportCard(options) : report();
    },
    async importCard(options) {
      calls.import = options;
      return overrides.importCard ? overrides.importCard(options) : report();
    },
  };
  return { client: base, calls };
}

describe('CardTransferForm', () => {
  it('exports the selected card to the trimmed destination', async () => {
    const { client: c, calls } = client();
    render(<CardTransferForm client={c} worldId={WORLD_ID} cardId={CARD_ID} onImported={() => {}} />);

    fireEvent.change(screen.getByTestId('card-export-destination'), {
      target: { value: '  D:/backups/cards  ' },
    });
    fireEvent.click(screen.getByTestId('card-export-submit'));

    await waitFor(() => expect(screen.getByTestId('card-export-report')).toBeTruthy());
    expect(calls.export).toEqual({
      worldId: WORLD_ID,
      cardId: CARD_ID,
      destination: 'D:/backups/cards',
    });
    expect(screen.getByTestId('card-export-hash').textContent).toBe('c'.repeat(64));
  });

  it('refuses an empty destination without calling the host', async () => {
    const { client: c, calls } = client();
    render(<CardTransferForm client={c} worldId={WORLD_ID} cardId={CARD_ID} onImported={() => {}} />);

    fireEvent.click(screen.getByTestId('card-export-submit'));

    await waitFor(() => expect(screen.getByTestId('card-export-error')).toBeTruthy());
    expect(calls.export).toBeUndefined();
  });

  it('imports an artifact directory and re-reads the list', async () => {
    const { client: c, calls } = client();
    const onImported = vi.fn();
    render(<CardTransferForm client={c} worldId={WORLD_ID} onImported={onImported} />);

    fireEvent.change(screen.getByTestId('card-import-source'), {
      target: { value: 'D:/backups/cards/character-BBBB' },
    });
    fireEvent.click(screen.getByTestId('card-import-submit'));

    await waitFor(() => expect(onImported).toHaveBeenCalled());
    expect(calls.import).toEqual({
      worldId: WORLD_ID,
      source: 'D:/backups/cards/character-BBBB',
    });
    expect(screen.getByTestId('card-import-report')).toBeTruthy();
  });

  it('reports a host refusal instead of pretending the import worked', async () => {
    const { client: c } = client({
      importCard: async () => {
        throw {
          code: 'INVALID_ARGUMENT',
          message: 'manifest.json lists a file that is not present',
          details: { reason: 'card-file-set-mismatch' },
          correlation_id: 'studio-0053',
        };
      },
    });
    render(<CardTransferForm client={c} worldId={WORLD_ID} onImported={() => {}} />);

    fireEvent.change(screen.getByTestId('card-import-source'), {
      target: { value: 'D:/backups/broken' },
    });
    fireEvent.click(screen.getByTestId('card-import-submit'));

    await waitFor(() => expect(screen.getByTestId('card-import-error')).toBeTruthy());
    expect(screen.queryByTestId('card-import-report')).toBeNull();
  });
});
