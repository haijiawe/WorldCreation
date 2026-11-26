/**
 * Transport tests for the growth-journal client.
 *
 * Two things are load-bearing here and both are asserted against `invoke` itself:
 *
 *   * the argument is `world_id`, snake_case, because the host command carries
 *     `rename_all = "snake_case"` — a camel-case key arrives as a missing field;
 *   * a report is only displayed if its own numbers are possible. `growth_export` guarantees
 *     `records_written + skipped === narrative_rows`, and the panel prints those figures side by
 *     side, so a report that cannot satisfy its own arithmetic is refused rather than rendered.
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  GROWTH_EXPORT_COMMAND,
  GrowthDecodeError,
  GrowthRequestError,
  createTauriGrowthClient,
  parseGrowthReport,
} from './client';
import {
  GROWTH_WORLD_ID,
  growthReport,
  growthReportAllSkipped,
  growthReportNoStore,
  growthReportWithRecords,
} from './fixtures';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  invokeMock.mockReset();
});

describe('growth client / the wire shape', () => {
  it('sends world_id snake_case and decodes the report', async () => {
    invokeMock.mockResolvedValue(growthReportWithRecords());

    const report = await createTauriGrowthClient().export(GROWTH_WORLD_ID);

    expect(invokeMock).toHaveBeenCalledWith(GROWTH_EXPORT_COMMAND, {
      world_id: GROWTH_WORLD_ID,
    });
    expect(report.records_written).toBe(2);
    expect(report.narrative_rows).toBe(3);
    expect(report.skipped.subject_is_not_a_being).toBe(1);
  });

  it('omits world_id entirely when there is no world, rather than sending null', async () => {
    invokeMock.mockResolvedValue(growthReport());

    await createTauriGrowthClient().export(null);

    // `Option<String>` with a present-but-null value is a decode error, and a blank string would
    // read as a real id — so the key must be absent, not empty.
    expect(invokeMock).toHaveBeenCalledWith(GROWTH_EXPORT_COMMAND, {});
    const [, payload] = invokeMock.mock.calls[0] ?? [];
    expect(Object.keys(payload as Record<string, unknown>)).toEqual([]);
  });

  it('refuses a blank world id before invoking', async () => {
    await expect(createTauriGrowthClient().export('   ')).rejects.toBeInstanceOf(
      GrowthRequestError,
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a report about a different world than the one requested', async () => {
    invokeMock.mockResolvedValue(growthReport({ world_id: 'fedcba9876543210' }));

    await expect(createTauriGrowthClient().export(GROWTH_WORLD_ID)).rejects.toThrow(
      /was requested/,
    );
  });
});

describe('growth client / the counts must be possible', () => {
  it('refuses a report whose written + skipped rows do not add up to the rows read', async () => {
    invokeMock.mockResolvedValue(
      growthReport({ records_written: 5, narrative_rows: 3, skipped: { subject_is_not_a_being: 0, other_kind: 0 } }),
    );

    await expect(createTauriGrowthClient().export(GROWTH_WORLD_ID)).rejects.toBeInstanceOf(
      GrowthDecodeError,
    );
  });

  it('refuses "there is no narrative database" when the same report claims rows', () => {
    // A missing store is decided before anything is read, so it can only ever be zero rows. A
    // report that says both would be the exact confusion the panel exists to prevent.
    expect(() =>
      parseGrowthReport({ ...growthReportNoStore(), narrative_rows: 4, records_written: 4 }),
    ).toThrow(/no rows to read/);
  });

  it('accepts the two honest zero-record reports and keeps them distinguishable', () => {
    // Same "0 written" headline, different reason: one is an empty store, the other is no store.
    const emptyStore = parseGrowthReport(growthReport());
    const noStore = parseGrowthReport(growthReportNoStore());
    const allSkipped = parseGrowthReport(growthReportAllSkipped());

    expect(emptyStore.reason).toBeNull();
    expect(emptyStore.narrative_rows).toBe(0);
    expect(noStore.reason).toBe('narrative-store-missing');
    expect(allSkipped.reason).toBeNull();
    expect(allSkipped.narrative_rows).toBe(4);
    expect(allSkipped.records_written).toBe(0);
  });
});
