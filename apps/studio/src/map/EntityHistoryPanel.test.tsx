/**
 * 履历面板（EntityHistoryPanel）的测试。
 *
 * 这一块最容易错的不是排版，而是把三种「没有行」画成同一个样子：
 * 读到事件少、确实没记到、根本读不出来。所以每个用例都同时断言**另一支不出现**。
 */
import { render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { EntityHistoryDto, EntityHistoryRow } from '@worldcreation/contracts';
import { ErrorCode } from '@worldcreation/contracts';

import { EntityHistoryPanel } from './EntityHistoryPanel';
import {
  HistoryReadError,
  createStubEntityHistoryClient,
  type EntityHistoryClient,
} from '../state/history/client';

const WORLD = '11111111111111111111111111111111';
const BEING = 'BEINGAAAAAAAAAAAAAAAAAAAAA';

function row(overrides: Partial<EntityHistoryRow> = {}): EntityHistoryRow {
  return {
    tick: '40',
    sequence: 1,
    kind: 'being.born',
    kind_name: '出生',
    summary: '阿灰出生了。',
    place_id: 'LOCATIONAAAAAAAAAAAAAAAAAA',
    place_name: '渡口',
    source: 'live',
    ...overrides,
  };
}

function historyDto(overrides: Partial<EntityHistoryDto> = {}): EntityHistoryDto {
  return {
    world_id: WORLD,
    entity_id: BEING,
    entity_kind: 'being',
    entity_kind_name: '人',
    order: 'newest_first',
    now_tick: '40',
    limit: 100,
    returned: 1,
    truncated: false,
    coverage: 'complete',
    notes: [],
    rows: [row()],
    ...overrides,
  };
}

function renderPanel(
  client: EntityHistoryClient | undefined,
  entityId: string = BEING,
): ReturnType<typeof render> {
  return render(
    <EntityHistoryPanel
      worldId={WORLD}
      entityId={entityId}
      entityName="阿灰"
      client={client}
      onClose={vi.fn()}
    />,
  );
}

describe('EntityHistoryPanel / 打开', () => {
  it('挂上就用世界与实体问一次，并把名字放进标题', async () => {
    const reads: { entityId: string; worldId: string; limit: number | undefined }[] = [];
    const client = createStubEntityHistoryClient({
      answers: { [BEING]: historyDto() },
      onRead: (entityId, worldId, limit) => {
        reads.push({ entityId, worldId, limit });
      },
    });

    renderPanel(client);

    await waitFor(() => {
      expect(screen.getByTestId('entity-history-rows')).toBeTruthy();
    });
    expect(reads).toHaveLength(1);
    expect(reads[0]?.entityId).toBe(BEING);
    expect(reads[0]?.worldId).toBe(WORLD);
    // 没给 limit：交给宿主补 100，本地不替它决定。
    expect(reads[0]?.limit).toBeUndefined();
    expect(screen.getByTestId('entity-history').textContent).toContain('阿灰 的履历');
  });
});

describe('EntityHistoryPanel / 有历史', () => {
  it('按宿主给的顺序逐行列出 tick、中文种类、摘要与地点', async () => {
    const client = createStubEntityHistoryClient({
      answers: {
        [BEING]: historyDto({
          returned: 2,
          rows: [
            row({
              tick: '52',
              sequence: 3,
              kind: 'life.illness',
              kind_name: '染病',
              summary: '阿灰病了一场。',
              place_name: '渡口',
            }),
            row({ tick: '40', sequence: 1, kind: 'being.born', kind_name: '出生' }),
          ],
        }),
      },
    });

    renderPanel(client);

    const list = await screen.findByTestId('entity-history-rows');
    const rows = list.querySelectorAll('.loc-history__row');
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain('tick 52');
    expect(rows[0]?.textContent).toContain('染病');
    expect(rows[0]?.textContent).toContain('阿灰病了一场。');
    expect(rows[0]?.textContent).toContain('在 渡口');
    expect(rows[1]?.textContent).toContain('tick 40');
    expect(screen.queryByTestId('entity-history-empty')).toBeNull();
    expect(screen.queryByTestId('entity-history-error')).toBeNull();
  });
});

describe('EntityHistoryPanel / 空历史', () => {
  it('读到空行时说「还没记到它做过什么事」，而不是说读不出来', async () => {
    const client = createStubEntityHistoryClient({
      answers: {
        [BEING]: historyDto({
          returned: 0,
          rows: [],
          notes: ['物质层的变更没有落盘，这一段没记。'],
        }),
      },
    });

    renderPanel(client);

    const empty = await screen.findByTestId('entity-history-empty');
    expect(empty.textContent).toContain('还没记到它做过什么事');
    // 宿主给的「这一段没记」必须上屏，不能只在日志里。
    expect(screen.getByTestId('entity-history-notes').textContent).toContain('这一段没记');
    expect(screen.queryByTestId('entity-history-error')).toBeNull();
    expect(screen.queryByTestId('entity-history-rows')).toBeNull();
  });
});

describe('EntityHistoryPanel / 读失败', () => {
  it('读不出来时给原因码，且不画成空历史', async () => {
    const client = createStubEntityHistoryClient({
      error: new HistoryReadError('这个世界里没有这个实体。', {
        code: ErrorCode.InvalidArgument,
        reason: 'unknown-entity',
      }),
    });

    renderPanel(client);

    const failure = await screen.findByTestId('entity-history-error');
    expect(failure.textContent).toContain('履历读不出来');
    expect(failure.textContent).toContain('unknown-entity');
    expect(screen.queryByTestId('entity-history-empty')).toBeNull();
  });

  it('没接上读口时也说读不出来，而不是留白', async () => {
    renderPanel(undefined);

    const failure = await screen.findByTestId('entity-history-error');
    expect(failure.textContent).toContain('没有接上履历读口');
    expect(screen.queryByTestId('entity-history-empty')).toBeNull();
  });
});
