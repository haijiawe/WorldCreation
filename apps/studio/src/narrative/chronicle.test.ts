/**
 * 编年史分组的单元测试：只测纯函数，不渲染组件。
 *
 * 这一层最容易出错的地方是**顺序**：组间降序、组内升序。把它单独测掉，
 * 面板层的测试就只需要关心“分组有没有被画出来”。
 */
import { describe, expect, it } from 'vitest';

import type { NarrativeRow } from './client';
import { groupRowsByTick, sequenceRange } from './chronicle';

function row(tick: number, sequence: number, text = `t${tick}s${sequence}`): NarrativeRow {
  return {
    tick,
    sequence,
    proposal_id: `proposal-${tick}-${sequence}`,
    text,
    text_hash: '0'.repeat(64),
    intact: true,
  };
}

describe('groupRowsByTick', () => {
  it('groups by tick with the newest tick first', () => {
    const groups = groupRowsByTick([row(100, 0), row(4200, 0), row(7, 0)]);

    expect(groups.map((group) => group.tick)).toEqual([4_200, 100, 7]);
  });

  it('keeps sequence ascending inside one tick', () => {
    const groups = groupRowsByTick([row(4200, 2), row(4200, 0), row(4200, 1)]);

    expect(groups).toHaveLength(1);
    expect(groups[0]?.rows.map((item) => item.sequence)).toEqual([0, 1, 2]);
  });

  it('does not modify the array it was given', () => {
    const rows = [row(100, 0), row(4200, 0)];
    const before = rows.map((item) => item.tick);

    groupRowsByTick(rows);

    expect(rows.map((item) => item.tick)).toEqual(before);
  });

  it('returns no groups for no rows', () => {
    expect(groupRowsByTick([])).toEqual([]);
  });

  it('keeps every row exactly once', () => {
    const rows = [row(1, 0), row(1, 1), row(2, 0), row(3, 7)];

    const flattened = groupRowsByTick(rows).flatMap((group) => group.rows);

    expect(flattened).toHaveLength(rows.length);
    expect(new Set(flattened.map((item) => `${item.tick}-${item.sequence}`)).size).toBe(rows.length);
  });

  it('still groups rows whose tick is tick zero', () => {
    // tick 0 是世界的第一次观测，是真实刻度；不能因为“0 是假值”就并到别处。
    const groups = groupRowsByTick([row(0, 0), row(0, 1)]);

    expect(groups).toHaveLength(1);
    expect(groups[0]?.tick).toBe(0);
  });
});

describe('sequenceRange', () => {
  it('reports the lowest and highest sequence', () => {
    expect(sequenceRange([row(1, 3), row(1, 9), row(1, 5)])).toEqual({ first: 3, last: 9 });
  });

  it('reports null for an empty group', () => {
    expect(sequenceRange([])).toBeNull();
  });
});
