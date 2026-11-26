/**
 * Panel tests for the advance control.
 *
 * The centre of gravity is the three-way distinction between a complete advance, a
 * deadline-truncated one and a refusal. All three end with the same button press, and confusing
 * any two produces a specific bad outcome:
 *
 *   * calling a truncated advance "done" overstates what happened;
 *   * calling it "failed" invites a retry that advances the world again;
 *   * calling a refusal "partial" would claim the world moved when it did not.
 *
 * Each outcome carries its own `data-verdict`, so these assertions name the story that was told
 * rather than matching Chinese prose.
 *
 * Nothing here ever expects a mount-time advance: the command writes a world, so it must not run
 * because a panel appeared on screen.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import {
  ADVANCE_MAX_TICKS,
  createStubAdvanceClient,
  type AdvanceClient,
  type AdvanceReport,
} from './client';
import {
  ADVANCE_WORLD_ID,
  advanceReport,
  advanceReportPartial,
} from './fixtures';
import { AdvanceControl } from './AdvanceControl';

/** A recording client over the stub, so both the answers and the call log are available. */
function stub(reports: readonly AdvanceReport[], error?: unknown) {
  const stubClient = createStubAdvanceClient({ reports, error });
  const client: AdvanceClient = {
    advance: vi.fn(stubClient.advance),
  };
  return { client, calls: stubClient.calls, advanceSpy: vi.mocked(client.advance) };
}

/** Render the panel, press one step button, and return the harness for assertions. */
function advanceOnce(
  reports: readonly AdvanceReport[],
  step: number,
  options: { error?: unknown; onAdvanced?: (tick: string) => void } = {},
) {
  const harness = stub(reports, options.error);
  const onAdvanced = options.onAdvanced ?? vi.fn();
  render(
    <AdvanceControl
      client={harness.client}
      worldId={ADVANCE_WORLD_ID}
      onAdvanced={onAdvanced}
    />,
  );
  fireEvent.click(screen.getByTestId(`advance-${step}`));
  return { ...harness, onAdvanced };
}

describe('AdvanceControl / it writes, so it waits for a click', () => {
  it('does nothing on mount and says so', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={ADVANCE_WORLD_ID} />);

    expect(screen.getByTestId('advance-idle')).toBeTruthy();
    expect(screen.getByTestId('advance-not-reading').textContent).toContain('推进不是查询');
    // The decisive assertion: mounting a panel must not advance a world.
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });

  it('offers exactly the four steps, the largest equal to the host cap', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={ADVANCE_WORLD_ID} />);

    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(false);
    }
    // A button that offered more than the cap would produce a refusal the user could have avoided.
    expect(screen.getByTestId('advance-cap').textContent).toContain(String(ADVANCE_MAX_TICKS));
  });

  it('disables every step without a world instead of guessing which world to advance', () => {
    const harness = stub([advanceReport()]);

    render(<AdvanceControl client={harness.client} worldId={null} />);

    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(true);
    }
    expect(screen.getByTestId('advance-no-world')).toBeTruthy();
    fireEvent.click(screen.getByTestId('advance-10'));
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / what a completed advance reports', () => {
  it('sends the pressed step and reports the new tick, then hands it to onAdvanced', async () => {
    const onAdvanced = vi.fn();
    // Ten ticks asked for, ten ticks reported: the one case where "complete" is the honest word.
    const harness = advanceOnce([advanceReport({ from_tick: '32', to_tick: '42' })], 10, {
      onAdvanced,
    });

    // The panel asks for the step that was pressed, not for the ticks that ended up running.
    expect(harness.calls).toEqual([{ worldId: ADVANCE_WORLD_ID, ticks: 10 }]);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    const report = screen.getByTestId('advance-report');
    expect(report.getAttribute('data-verdict')).toBe('complete');
    expect(screen.getByTestId('advance-to-tick').textContent).toBe('42');
    expect(onAdvanced).toHaveBeenCalledWith('42');
  });

  it('does not call onAdvanced when the advance is refused', async () => {
    const onAdvanced = vi.fn();
    advanceOnce([advanceReport()], 100, {
      error: {
        code: 'INVALID_ARGUMENT',
        message: 'no world is open',
        correlation_id: 'corr-x',
        details: { reason: 'advance_too_many_ticks', max_ticks: 1000, requested_ticks: 5000 },
      },
      onAdvanced,
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    // A callback fired on a failure would hand the caller a tick that never existed.
    expect(onAdvanced).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / a truncated advance is neither done nor failed', () => {
  it('says how much actually ran when the host stopped at its deadline', async () => {
    advanceOnce([advanceReportPartial()], 1000);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    const report = screen.getByTestId('advance-report');
    // The one verdict a two-way done/failed model cannot express.
    expect(report.getAttribute('data-verdict')).toBe('partial');
    expect(screen.getByTestId('advance-ran').textContent).toBe('61 / 1000 tick');
    expect(screen.getByTestId('advance-from-tick').textContent).toBe('100');
    expect(screen.getByTestId('advance-to-tick').textContent).toBe('161');
    // It is a success: the committed ticks were saved, so this is not an error card.
    expect(screen.queryByTestId('advance-error')).toBeNull();
  });

  it('calls a full advance complete even when the world started at a high tick', async () => {
    advanceOnce([advanceReport({ from_tick: '900', to_tick: '1000' })], 100);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-report').getAttribute('data-verdict')).toBe('complete');
  });

  it('refuses to call a same-tick report complete: the clock did not move', async () => {
    // Not producible by the host for a normal request, but the panel must not paper over it.
    advanceOnce([advanceReport({ from_tick: '7', to_tick: '7', events: 0 })], 10);

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-report').getAttribute('data-verdict')).toBe('nothing');
  });
});

describe('AdvanceControl / failures show the reason word', () => {
  it('shows the reason word, the code and the correlation id of a refusal', async () => {
    advanceOnce([advanceReport()], 1000, {
      error: {
        code: 'INVALID_ARGUMENT',
        message: 'advance_world accepts at most 1000 ticks per call, but 5000 were requested',
        correlation_id: 'corr-9',
        details: { reason: 'advance_too_many_ticks', max_ticks: 1000, requested_ticks: 5000 },
      },
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    const card = screen.getByTestId('advance-error');
    expect(card.getAttribute('data-verdict')).toBe('failed');
    expect(card.getAttribute('data-reason')).toBe('advance_too_many_ticks');
    expect(card.getAttribute('data-code')).toBe('INVALID_ARGUMENT');
    expect(screen.getByTestId('advance-failure-reason').textContent).toContain(
      'advance_too_many_ticks',
    );
    expect(screen.getByTestId('advance-failure-correlation').textContent).toContain('corr-9');
  });

  it('says the host gave no reason when it gave none', async () => {
    advanceOnce([advanceReport()], 10, {
      error: {
        code: 'INTERNAL',
        message: 'the world advanced to tick 61 but the save failed: disk full',
        correlation_id: 'corr-10',
      },
    });

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    expect(screen.getByTestId('advance-error').getAttribute('data-reason')).toBe('');
    expect(screen.getByTestId('advance-failure-reason').textContent).toContain('没有给出 reason');
    expect(screen.getByTestId('advance-failure-detail').textContent).toContain('save failed');
  });

  it('shows the local reason when the client refuses before sending', async () => {
    const harness = stub([advanceReport()]);
    const client: AdvanceClient = {
      advance: vi.fn(async () => {
        throw new Error('the world session did not answer within 30000 ms');
      }),
    };
    render(<AdvanceControl client={client} worldId={ADVANCE_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('advance-1'));

    await waitFor(() => {
      expect(screen.getByTestId('advance-error')).toBeTruthy();
    });
    // A timeout carries no code from a catalog search, only the host's message.
    expect(screen.getByTestId('advance-failure-detail').textContent).toContain('did not answer');
    expect(harness.advanceSpy).not.toHaveBeenCalled();
  });
});

describe('AdvanceControl / one advance at a time', () => {
  it('disables every step while an advance is in flight', async () => {
    // A holder rather than a bare `let`: the assignment happens inside the promise executor, so
    // control-flow analysis cannot see it and would type the variable as `never` at the call site.
    const gate: { release: ((report: AdvanceReport) => void) | null } = { release: null };
    const pending = new Promise<AdvanceReport>((resolve) => {
      gate.release = resolve;
    });
    const client: AdvanceClient = { advance: vi.fn(() => pending) };

    render(<AdvanceControl client={client} worldId={ADVANCE_WORLD_ID} />);
    fireEvent.click(screen.getByTestId('advance-100'));

    expect(await screen.findByTestId('advance-busy')).toBeTruthy();
    for (const step of [1, 10, 100, 1000]) {
      const button = screen.getByTestId(`advance-${step}`) as HTMLButtonElement;
      expect(button.disabled).toBe(true);
    }
    // Clicking again while busy must not queue a second write.
    fireEvent.click(screen.getByTestId('advance-1'));
    expect(vi.mocked(client.advance)).toHaveBeenCalledTimes(1);

    gate.release?.(advanceReport());

    await waitFor(() => {
      expect(screen.getByTestId('advance-report')).toBeTruthy();
    });
  });
});
