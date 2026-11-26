/**
 * Transport tests for the advance client.
 *
 * Three things are load-bearing and all three are asserted against `invoke` itself:
 *
 *   * the arguments are `world_id` and `ticks`, snake_case, because the host command carries
 *     `rename_all = "snake_case"` — a camel-case key arrives as a missing argument;
 *   * a report is only displayed if its own numbers are possible: the clock did not run backwards,
 *     the call did not run more ticks than it accepts, and both ticks survived JSON exactly;
 *   * an impossible tick count is refused *before* the round trip, so the world is not advanced by
 *     a call whose answer the client would then reject.
 *
 * The last one is why the range check lives in the client as well as the host: a request the
 * client is about to refuse must never reach a command that writes.
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  ADVANCE_MAX_TICKS,
  ADVANCE_WORLD_COMMAND,
  AdvanceDecodeError,
  AdvanceRequestError,
  createTauriAdvanceClient,
  parseAdvanceReport,
  ticksRun,
} from './client';
import {
  ADVANCE_STATE_HASH,
  ADVANCE_WORLD_ID,
  advanceReport,
  advanceReportLater,
  advanceReportOneTick,
  advanceReportPartial,
} from './fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe('advance client / the wire shape', () => {
  it('sends world_id and ticks snake_case and decodes the report', async () => {
    invokeMock.mockResolvedValue(advanceReport());

    const report = await createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, 100);

    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, {
      world_id: ADVANCE_WORLD_ID,
      ticks: 100,
    });
    expect(report.from_tick).toBe('0');
    expect(report.to_tick).toBe('100');
    expect(report.events).toBe(137);
    expect(report.state_hash).toBe(ADVANCE_STATE_HASH);
  });

  it('omits world_id when there is no world, but always sends ticks', async () => {
    invokeMock.mockResolvedValue(advanceReport());

    await createTauriAdvanceClient().advance(null, 10);

    // `Option<String>` with a present-but-null value is a decode error, and a blank string would
    // read as a real id — so the key must be absent. `ticks` has no such escape hatch.
    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, { ticks: 10 });
    const [, payload] = invokeMock.mock.calls[0] ?? [];
    expect(Object.keys(payload as Record<string, unknown>)).toEqual(['ticks']);
  });

  it('refuses a tick count outside 1..=max before invoking', async () => {
    const client = createTauriAdvanceClient();

    // Each of these is a request the host would refuse with INVALID_ARGUMENT. Refusing it here
    // means the write command is never called at all.
    await expect(client.advance(ADVANCE_WORLD_ID, 0)).rejects.toBeInstanceOf(AdvanceRequestError);
    await expect(
      client.advance(ADVANCE_WORLD_ID, ADVANCE_MAX_TICKS + 1),
    ).rejects.toBeInstanceOf(AdvanceRequestError);
    await expect(client.advance(ADVANCE_WORLD_ID, 1.5)).rejects.toBeInstanceOf(
      AdvanceRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('accepts the cap itself', async () => {
    invokeMock.mockResolvedValue(advanceReport({ to_tick: '1000' }));

    await createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, ADVANCE_MAX_TICKS);

    expect(invokeMock).toHaveBeenCalledWith(ADVANCE_WORLD_COMMAND, {
      world_id: ADVANCE_WORLD_ID,
      ticks: 1000,
    });
  });

  it('refuses a blank world id before invoking', async () => {
    await expect(createTauriAdvanceClient().advance('   ', 5)).rejects.toBeInstanceOf(
      AdvanceRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a report about a different world than the one requested', async () => {
    invokeMock.mockResolvedValue(advanceReport({ world_id: 'fedcba9876543210fedcba9876543210' }));

    await expect(createTauriAdvanceClient().advance(ADVANCE_WORLD_ID, 100)).rejects.toBeInstanceOf(
      AdvanceDecodeError,
    );
  });
});

describe('advance client / the report must be possible', () => {
  it('refuses a clock that runs backwards', () => {
    // to_tick < from_tick would be printed as "advanced", so it is refused instead.
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '100', to_tick: '99' }))).toThrow(
      /backwards/,
    );
  });

  it('refuses a report that claims more ticks ran than one call accepts', () => {
    expect(() =>
      parseAdvanceReport(advanceReport({ from_tick: '0', to_tick: String(ADVANCE_MAX_TICKS + 1) })),
    ).toThrow(/at most/);
  });

  it('refuses a tick string that a JSON number cannot hold exactly', () => {
    // 2^53 + 1 is representable as a u64 but not as a JavaScript number: parsing it would silently
    // round to 2^53 and print a tick the world never stood at.
    expect(() =>
      parseAdvanceReport(advanceReport({ from_tick: '0', to_tick: '9007199254740993' })),
    ).toThrow(/not exactly representable/);
  });

  it('refuses tick strings with sign or padding', () => {
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '+0' }))).toThrow(/decimal u64/);
    expect(() => parseAdvanceReport(advanceReport({ from_tick: '007' }))).toThrow(/decimal u64/);
  });

  it('refuses a hash or world id of the wrong shape', () => {
    expect(() => parseAdvanceReport(advanceReport({ state_hash: 'abc' }))).toThrow(/64 lowercase/);
    expect(() => parseAdvanceReport(advanceReport({ world_id: '5b' }))).toThrow(/32 lowercase/);
    expect(() =>
      parseAdvanceReport(advanceReport({ state_hash: ADVANCE_STATE_HASH.toUpperCase() })),
    ).toThrow(/lowercase/);
  });

  it('refuses negative or fractional counters', () => {
    expect(() => parseAdvanceReport(advanceReport({ events: -1 }))).toThrow(/non-negative/);
    expect(() => parseAdvanceReport(advanceReport({ elapsed_ms: 1.5 }))).toThrow(/safe integer/);
  });

  it('accepts a complete advance, a one-tick advance and a deadline-truncated one alike', () => {
    // All three are successes; only the third describes less work than was asked for.
    expect(ticksRun(parseAdvanceReport(advanceReport()))).toBe(100);
    expect(ticksRun(parseAdvanceReport(advanceReportOneTick()))).toBe(1);
    expect(ticksRun(parseAdvanceReport(advanceReportPartial()))).toBe(61);
  });

  it('keeps two advances from the same world distinguishable by tick and hash', () => {
    const first = parseAdvanceReport(advanceReport());
    const second = parseAdvanceReport(advanceReportLater());

    expect(first.to_tick).toBe('100');
    expect(second.to_tick).toBe('200');
    expect(first.state_hash).not.toBe(second.state_hash);
  });
});
