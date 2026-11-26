/**
 * Where the AI panel's "recently rejected proposals" list comes from.
 *
 * The frozen `AiStatusDto` (contract §4.6) carries rejection COUNTS
 * (`proposals_rejected`, `proposals_expired`) and no list: there is no
 * `recent_rejections` field, and inventing one here is exactly what §4.6/§4.7
 * forbid ("按契约字段原样，不要自创字段"). The rejection rows that DO exist on
 * the wire are the `proposal.*` events of §4.2, which the existing `event_feed`
 * projection already exposes — each event's `kind` is the stable rejection code
 * (`proposal.stale`, `proposal.unknown_kind`, `proposal.malformed`), and its
 * `summary` is opaque display text.
 *
 * So this module is a pure projection of the read-only event feed into the AI
 * panel's list. It adds no wire field, no command, and no second DTO:
 *
 *   proposal.stale        -> rejected: proposal was based on an outdated revision
 *   proposal.unknown_kind -> rejected: proposal kind is not one this world knows
 *   proposal.malformed    -> rejected: proposal body failed validation
 *
 * `proposal.expired` and `proposal.accepted` are deliberately NOT in the list:
 * they are separate outcomes with their own counters (§4.6), and folding them
 * into "rejected" would double-count what the badge already shows.
 *
 * Nothing here parses `summary`; the kind is the code, the summary is text.
 */
import type { EventRow } from '@worldcreation/contracts';

import type { ProjectionQueryOptions, WorldProjectionClient } from '../projection/client';

/** The three §4.2 event kinds that mean "this proposal was rejected". */
export const REJECTION_KINDS = [
  'proposal.stale',
  'proposal.unknown_kind',
  'proposal.malformed',
] as const;

export type RejectionKind = (typeof REJECTION_KINDS)[number];

/** Short Chinese label per rejection code; the raw kind is still shown verbatim. */
export const REJECTION_LABELS: Record<RejectionKind, string> = {
  'proposal.stale': '提案基于过期 revision 被拒绝',
  'proposal.unknown_kind': '未知提案类型被拒绝',
  'proposal.malformed': '提案格式不合法被拒绝',
};

/** One rejected proposal, as displayed by the panel. */
export interface RejectedProposal {
  /** u64 decimal string, kept verbatim (it is also the sort key). */
  readonly sequence: string;
  /** u64 decimal string, kept verbatim. */
  readonly tick: string;
  /** The rejection code: the event `kind`, displayed as-is (e.g. `proposal.stale`). */
  readonly code: RejectionKind;
  /** Human label for the code; display only. */
  readonly label: string;
  /** Opaque event summary (§5.3): rendered verbatim, never parsed. */
  readonly detail: string;
  /** Entity id of the proposal subject, opaque text. */
  readonly subjectId: string;
}

/** Whether an event kind is one of the three rejection codes. */
export function isRejectionKind(kind: string): kind is RejectionKind {
  return (REJECTION_KINDS as readonly string[]).includes(kind);
}

/**
 * Newest-first slice of the rejection rows already fetched for the feed.
 *
 * `limit` is clamped, never trusted: the panel asks for 5, and a caller asking
 * for a negative or fractional count gets an empty list rather than a slice
 * surprise. Sorting is by `sequence` as a u64 decimal string (BigInt), not as a
 * `number`, so a feed past 2^53 still sorts correctly.
 */
export function selectRecentRejections(
  rows: readonly EventRow[],
  limit = 5,
): RejectedProposal[] {
  const cap = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 0;
  if (cap === 0) {
    return [];
  }
  return rows
    .filter((row): row is EventRow & { kind: RejectionKind } => isRejectionKind(row.kind))
    .map((row) => ({
      sequence: row.sequence,
      tick: row.tick,
      code: row.kind,
      label: REJECTION_LABELS[row.kind],
      detail: row.summary,
      subjectId: row.subject_id,
    }))
    .sort((left, right) => compareU64(right.sequence, left.sequence))
    .slice(0, cap);
}

/**
 * The read-only feed the panel consumes, injected so the panel itself never
 * holds a `WorldProjectionClient` (and so its tests need no projection fixture).
 */
export interface AiRejectionSource {
  recentRejections(limit: number): Promise<readonly RejectedProposal[]>;
}

/**
 * Adapter over the existing `event_feed` projection.
 *
 * `scanLimit` is how many of the newest events are examined: rejection codes are
 * sparse (most events are world events), so one page of the feed is scanned and
 * the newest rejections inside it are kept. A rejection older than that page is
 * simply not shown — the panel says so in its own copy rather than pretending
 * the list is complete, and paging the whole feed from a side panel would be a
 * second, independent pagination state for no display gain.
 */
export function createEventFeedRejectionSource(
  client: WorldProjectionClient,
  worldId: string,
  scanLimit = 100,
): AiRejectionSource {
  return {
    async recentRejections(limit: number) {
      const options: ProjectionQueryOptions = { worldId, cursor: null, limit: scanLimit };
      const page = await client.queryEvents(options);
      return selectRecentRejections(page.rows, limit);
    },
  };
}

/** Compares two u64 decimal strings without going through `number`. */
function compareU64(left: string, right: string): number {
  const a = BigInt(left);
  const b = BigInt(right);
  if (a < b) {
    return -1;
  }
  return a > b ? 1 : 0;
}