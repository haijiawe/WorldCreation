/**
 * The rejection list is derived, not stored: the frozen `AiStatusDto` has counts
 * and no list, so the panel reads the `proposal.*` events that already exist in
 * the `event_feed` projection (JOB-0005 §4.2) and treats the event `kind` as the
 * rejection code. These tests pin that derivation:
 *
 * - only the three rejection codes are listed (`proposal.expired` and
 *   `proposal.accepted` have their own §4.6 counters and must not be folded in);
 * - newest-first by `sequence` as a u64 decimal string, so a feed past 2^53 still
 *   orders correctly;
 * - the display cap is clamped, never trusted;
 * - `summary` is passed through as opaque text and never parsed.
 */
import type { EventRow } from '@worldcreation/contracts';
import { describe, expect, it, vi } from 'vitest';

import type { ProjectionPageOf, ProjectionQueryOptions } from '../projection/client';
import {
  createEventFeedRejectionSource,
  isRejectionKind,
  selectRecentRejections,
} from './rejections';

const SUBJECT = 'ENTAAAAAAAAAAAAAAAAAAAAAAA';

function row(sequence: string, kind: string, summary = `事件 ${sequence}`): EventRow {
  return {
    sequence,
    tick: '500',
    kind,
    subject_id: SUBJECT,
    place_id: null,
    place_name: null,
    summary,
  };
}

/** Mixed feed: rejections are sparse among ordinary world events. */
const FEED: EventRow[] = [
  row('9001', 'eat'),
  row('9002', 'proposal.stale', '提案基于 revision 41，当前 47'),
  row('9003', 'move'),
  row('9004', 'proposal.unknown_kind', '未知提案类型 "terraform"'),
  row('9005', 'proposal.expired'),
  row('9006', 'proposal.malformed', 'payload 缺少 kind'),
  row('9007', 'proposal.accepted'),
  row('9008', 'death'),
];

describe('selectRecentRejections', () => {
  it('keeps only the three rejection codes, newest first, with the code as label key', () => {
    const items = selectRecentRejections(FEED);

    expect(items.map((item) => item.sequence)).toEqual(['9006', '9004', '9002']);
    expect(items.map((item) => item.code)).toEqual([
      'proposal.malformed',
      'proposal.unknown_kind',
      'proposal.stale',
    ]);
    // The summary is opaque display text: carried verbatim, never parsed.
    expect(items[0]?.detail).toBe('payload 缺少 kind');
    expect(items[0]?.subjectId).toBe(SUBJECT);
    expect(items[0]?.tick).toBe('500');
    expect(items[0]?.label).toContain('格式');
  });

  it('never folds proposal.expired or proposal.accepted into the rejected list', () => {
    const items = selectRecentRejections(FEED);

    expect(items.some((item) => item.code === ('proposal.expired' as string))).toBe(false);
    expect(items.some((item) => item.code === ('proposal.accepted' as string))).toBe(false);
    expect(isRejectionKind('proposal.expired')).toBe(false);
    expect(isRejectionKind('proposal.accepted')).toBe(false);
    expect(isRejectionKind('eat')).toBe(false);
    expect(isRejectionKind('proposal.stale')).toBe(true);
  });

  it('caps the list at five newest rejections and clamps a hostile limit', () => {
    const many: EventRow[] = ['9101', '9102', '9103', '9104', '9105', '9106', '9107'].map(
      (sequence) => row(sequence, 'proposal.stale'),
    );

    expect(selectRecentRejections(many)).toHaveLength(5);
    expect(selectRecentRejections(many).map((item) => item.sequence)).toEqual([
      '9107',
      '9106',
      '9105',
      '9104',
      '9103',
    ]);
    expect(selectRecentRejections(many, 2).map((item) => item.sequence)).toEqual(['9107', '9106']);
    // A bad cap is an empty list, not a surprising slice.
    expect(selectRecentRejections(many, -1)).toEqual([]);
    expect(selectRecentRejections(many, 2.7)).toHaveLength(2);
    expect(selectRecentRejections(many, Number.NaN)).toEqual([]);
  });

  it('sorts by u64 sequence, not by Number (values above 2^53 stay ordered)', () => {
    const big = [
      row('9007199254740995', 'proposal.stale'),
      row('9007199254740993', 'proposal.malformed'),
      row('9007199254740994', 'proposal.unknown_kind'),
    ];

    expect(selectRecentRejections(big).map((item) => item.sequence)).toEqual([
      '9007199254740995',
      '9007199254740994',
      '9007199254740993',
    ]);
  });

  it('returns an empty list for a feed with no rejections', () => {
    expect(selectRecentRejections([row('1', 'eat'), row('2', 'move')])).toEqual([]);
    expect(selectRecentRejections([])).toEqual([]);
  });
});

describe('createEventFeedRejectionSource', () => {
  it('reads one scoped event_feed page and applies the requested cap', async () => {
    const queryEvents = vi.fn(
      async (_options: ProjectionQueryOptions): Promise<ProjectionPageOf<EventRow>> => ({
        world_id: 'world-1',
        view: 'event_feed',
        revision: '1',
        reset: false,
        rows: FEED,
        next_cursor: 'cursor-next',
        projection_hash: null,
      }),
    );
    const source = createEventFeedRejectionSource(
      {
        listWorlds: async () => [],
        queryWorldOverview: async () => {
          throw new Error('not used');
        },
        queryBeings: async () => {
          throw new Error('not used');
        },
        queryEvents,
      },
      'world-1',
      50,
    );

    const items = await source.recentRejections(2);

    expect(items.map((item) => item.sequence)).toEqual(['9006', '9004']);
    expect(queryEvents).toHaveBeenCalledWith({ worldId: 'world-1', cursor: null, limit: 50 });
  });
});