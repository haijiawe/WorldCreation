/**
 * Panel tests for the growth-journal export.
 *
 * The centre of gravity is the four-way distinction the panel exists to draw. Three of the four
 * produce a headline of "0 records written", and telling a user their world has no story when the
 * host merely could not find a file is the same class of lie as showing a broken store as an empty
 * list. Each outcome also carries a different `data-verdict`, so the assertions name the story
 * that was told rather than matching prose.
 *
 * Nothing here ever expects a mount-time export: the command writes files, so it must not run
 * because a panel appeared.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import {
  GrowthDecodeError,
  createStubGrowthClient,
  type GrowthClient,
  type GrowthExportReport,
} from './client';
import {
  GROWTH_WORLD_ID,
  growthReport,
  growthReportAllSkipped,
  growthReportNoStore,
  growthReportWithRecords,
} from './fixtures';
import { GrowthPanel } from './GrowthPanel';

/** A recording client over the stub, so both the answers and the call log are available. */
function stub(reports: readonly GrowthExportReport[], error?: unknown) {
  const stubClient = createStubGrowthClient({ reports, error });
  const client: GrowthClient = {
    export: vi.fn(stubClient.export),
  };
  return { client, calls: stubClient.calls, exportSpy: vi.mocked(client.export) };
}

/** Render the panel, press the button, and wait for an outcome. */
function exportOnce(reports: readonly GrowthExportReport[], error?: unknown) {
  const harness = stub(reports, error);
  render(<GrowthPanel client={harness.client} worldId={GROWTH_WORLD_ID} />);
  fireEvent.click(screen.getByTestId('growth-export'));
  return harness;
}

describe('GrowthPanel / it is an export, not a training run', () => {
  it('does nothing on mount and says so, because the command writes to disk', () => {
    const harness = stub([growthReportWithRecords()]);

    render(<GrowthPanel client={harness.client} worldId={GROWTH_WORLD_ID} />);

    expect(screen.getByTestId('growth-idle')).toBeTruthy();
    expect(screen.getByTestId('growth-not-training').textContent).toContain('不是训练');
    expect(screen.getByTestId('growth-not-training').textContent).toContain('不推进 tick');
    // The decisive assertion: mounting a panel must not write files.
    expect(harness.exportSpy).not.toHaveBeenCalled();
  });

  it('disables the button without a world instead of guessing which world to export', () => {
    const harness = stub([growthReport()]);

    render(<GrowthPanel client={harness.client} worldId={null} />);

    const button = screen.getByTestId('growth-export') as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    expect(screen.getByTestId('growth-no-world')).toBeTruthy();
    fireEvent.click(button);
    expect(harness.exportSpy).not.toHaveBeenCalled();
  });
});

describe('GrowthPanel / what came back', () => {
  it('reports the counts and both written paths on a normal export', async () => {
    const harness = exportOnce([growthReportWithRecords()]);

    const report = await screen.findByTestId('growth-report');
    expect(report.getAttribute('data-verdict')).toBe('written');
    expect(screen.getByTestId('growth-written').textContent).toBe('2');
    expect(screen.getByTestId('growth-rows').textContent).toBe('3');
    expect(screen.getByTestId('growth-skipped').textContent).toBe('1');
    expect(screen.getByTestId('growth-skipped-not-being').textContent).toBe('1');
    expect(screen.getByTestId('growth-skipped-other').textContent).toBe('0');
    expect(screen.getByTestId('growth-journal-path').textContent).toContain('journal.jsonl');
    expect(screen.getByTestId('growth-names-path').textContent).toContain('names.json');
    expect(harness.calls).toEqual([GROWTH_WORLD_ID]);
  });

  it('prints the arithmetic that makes the counts checkable', async () => {
    exportOnce([growthReportWithRecords()]);

    const line = await screen.findByTestId('growth-arithmetic');
    // 2 written + 1 skipped = 3 read. A user can verify this without reading Rust.
    expect(line.textContent).toContain('2');
    expect(line.textContent).toContain('1');
    expect(line.textContent).toContain('3');
  });

  it('separates "no narrative database yet" from "exported zero records"', async () => {
    const noStore = exportOnce([growthReportNoStore()]);

    const report = await screen.findByTestId('growth-report');
    expect(report.getAttribute('data-verdict')).toBe('no_store');
    expect(screen.getByTestId('growth-verdict').textContent).toBe('还没有叙事库');
    expect(screen.getByTestId('growth-reason').textContent).toBe('narrative-store-missing');
    // The wording that carries the distinction: an empty archive is the correct answer.
    expect(screen.getByTestId('growth-explanation').textContent).toContain('不是导出失败');
    expect(noStore.calls).toEqual([GROWTH_WORLD_ID]);
  });

  it('tells an empty store apart from a missing one', async () => {
    exportOnce([growthReport()]);

    const report = await screen.findByTestId('growth-report');
    expect(report.getAttribute('data-verdict')).toBe('empty_store');
    expect(screen.getByTestId('growth-verdict').textContent).toBe('叙事库是空的');
    expect(screen.queryByTestId('growth-reason')).toBeNull();
    expect(screen.getByTestId('growth-explanation').textContent).toContain('跟“找不到叙事库”是两件事');
  });

  it('says when rows existed but none of them belonged to a being', async () => {
    exportOnce([growthReportAllSkipped()]);

    const report = await screen.findByTestId('growth-report');
    expect(report.getAttribute('data-verdict')).toBe('nothing_to_write');
    expect(screen.getByTestId('growth-written').textContent).toBe('0');
    expect(screen.getByTestId('growth-rows').textContent).toBe('4');
    expect(screen.getByTestId('growth-skipped').textContent).toBe('4');
    expect(screen.getByTestId('growth-explanation').textContent).toContain('全部跳过');
  });
});

describe('GrowthPanel / when the export fails', () => {
  it('shows the failure with its reason and refuses to call it an empty archive', async () => {
    exportOnce(
      [],
      {
        code: 'INTERNAL',
        message: 'cannot write D:/data/worlds/x/growth/journal.jsonl',
        details: { reason: 'growth-dir-unwritable' },
        correlation_id: 'corr-3',
      },
    );

    const card = await screen.findByTestId('growth-error');
    expect(card.getAttribute('data-reason')).toBe('growth-dir-unwritable');
    expect(screen.getByTestId('growth-error-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('growth-error-reason').textContent).toBe('growth-dir-unwritable');
    expect(screen.getByTestId('growth-error-correlation').textContent).toBe('corr-3');
    expect(screen.getByTestId('growth-error-no-file').textContent).toContain('没有写成任何文件');
    // A failure is not a result: no counts, no paths, no verdict badge.
    expect(screen.queryByTestId('growth-report')).toBeNull();
    expect(screen.queryByTestId('growth-verdict')).toBeNull();
  });

  it('explains a report it had to refuse as a contract problem, not as an empty world', async () => {
    exportOnce([], new GrowthDecodeError('growth_export is internally inconsistent: 5 != 3'));

    const card = await screen.findByTestId('growth-error');
    // A receipt the client refused cannot be retried into a truthful one; it is a contract bug.
    expect(card.getAttribute('data-kind')).toBe('not_retryable');
    expect(screen.getByTestId('growth-error-code').textContent).toBe('INTERNAL');
    expect(screen.getByTestId('growth-error-detail').textContent).toContain('internally inconsistent');
    expect(screen.queryByTestId('growth-report')).toBeNull();
  });

  it('retries from the error card and can then succeed', async () => {
    const reports = [growthReportWithRecords()];
    const stubClient = createStubGrowthClient({ reports });
    let attempt = 0;
    const client: GrowthClient = {
      // First attempt fails, second succeeds: the retry must actually re-enter the pipeline.
      export: vi.fn(async (worldId: string | null) => {
        attempt += 1;
        if (attempt === 1) {
          throw {
            code: 'INTERNAL',
            message: 'locked',
            details: { reason: 'growth-dir-unwritable' },
            correlation_id: 'corr-4',
          };
        }
        return stubClient.export(worldId);
      }),
    };

    render(<GrowthPanel client={client} worldId={GROWTH_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('growth-export'));
    await screen.findByTestId('growth-error');

    fireEvent.click(screen.getByTestId('growth-error-retry'));

    await waitFor(() => {
      expect(screen.getByTestId('growth-report').getAttribute('data-verdict')).toBe('written');
    });
    expect(client.export).toHaveBeenCalledTimes(2);
  });
});
