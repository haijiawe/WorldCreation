/**
 * Fixtures for the advance tests.
 *
 * Every report here is one the host can actually produce, so the tests exercise the decoder on
 * real shapes rather than on convenient ones. The world id and the hash are lowercase hex of the
 * right length because the decoder checks that; a fixture with a short hash would fail for the
 * wrong reason and hide the assertion it was meant to support.
 */
import type { AdvanceReport } from './client';

/** A 32-digit lowercase hex world id, the shape `WorldId::to_hex()` prints. */
export const ADVANCE_WORLD_ID = '5b000000000000000000000000000000';

/**
 * A 64-digit lowercase hex state hash.
 *
 * Not a real hash of any world: the tests never recompute it, they only check that a value the
 * host could have sent survives decoding and that two different advances are distinguishable.
 */
export const ADVANCE_STATE_HASH =
  '24a1e3ff0c5d4b7a9e8f6d2c1b0a9584f3e2d1c0b9a8776655443322110ffeaa';

/** A complete 100-tick advance: the shape a fast machine answers with. */
export function advanceReport(overrides: Partial<AdvanceReport> = {}): AdvanceReport {
  return {
    world_id: ADVANCE_WORLD_ID,
    from_tick: '0',
    to_tick: '100',
    events: 137,
    elapsed_ms: 412,
    state_hash: ADVANCE_STATE_HASH,
    ...overrides,
  };
}

/** What a single-tick advance looks like: one click, one tick, a handful of events. */
export function advanceReportOneTick(): AdvanceReport {
  return advanceReport({ from_tick: '41', to_tick: '42', events: 3, elapsed_ms: 9 });
}

/**
 * An advance that stopped at the host's deadline: 100 ticks asked for, 61 committed.
 *
 * This is a success, not a failure — the ticks that committed are saved — so the panel must have a
 * story for it that is neither "done" nor "failed".
 */
export function advanceReportPartial(): AdvanceReport {
  return advanceReport({ from_tick: '100', to_tick: '161', events: 88, elapsed_ms: 20_004 });
}

/** A later advance from a different starting tick, with a different hash. */
export function advanceReportLater(): AdvanceReport {
  return advanceReport({
    from_tick: '100',
    to_tick: '200',
    events: 210,
    elapsed_ms: 388,
    state_hash: 'feeddccbbaa9988776655443322110000112233445566778899aabbccddeeff0',
  });
}
