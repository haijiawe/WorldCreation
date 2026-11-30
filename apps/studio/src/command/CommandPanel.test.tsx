import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { CommandPanel } from './CommandPanel';
import { createStubPlayerCommandClient, type PlayerCommandResult } from './client';

const WORLD_ID = 'cd2a6558ef097276249197751a22a9d7';
const LOCATION_ID = 'AJAAAAAAAAAAAAAAAAAAAAAAAB';
const BEING_ID = 'AEAAAAAAAAAAAAAAAAAAAAAAAB';

function result(overrides: Partial<PlayerCommandResult> = {}): PlayerCommandResult {
  return {
    command_id: 'ui-test',
    kind: 'set_market_tax',
    code: 'ACCEPTED',
    accepted: true,
    detail: '',
    tick: 4,
    revision: 4,
    commands_applied: 1,
    commands_rejected: 0,
    ...overrides,
  };
}

describe('CommandPanel', () => {
  it('keeps submit disabled without a world', () => {
    render(<CommandPanel client={createStubPlayerCommandClient({})} worldId={null} />);
    const button = screen.getByTestId('command-submit') as HTMLButtonElement;
    expect(button.disabled).toBe(true);
  });

  it('submits a tax command with the typed location and rate', async () => {
    const client = createStubPlayerCommandClient({ results: [result()] });
    render(<CommandPanel client={client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('command-location'), {
      target: { value: LOCATION_ID },
    });
    fireEvent.change(screen.getByTestId('command-tax-bp'), { target: { value: '800' } });
    fireEvent.click(screen.getByTestId('command-submit'));

    await waitFor(() => {
      expect(screen.getByTestId('command-result')).toBeTruthy();
    });
    expect(client.calls).toHaveLength(1);
    const request = client.calls[0]?.request;
    expect(request?.world_id).toBe(WORLD_ID);
    expect(request?.kind).toBe('set_market_tax');
    expect(request?.location).toBe(LOCATION_ID);
    expect(request?.tax_bp).toBe(800);
    expect(screen.getByTestId('command-result').textContent).toContain('ACCEPTED');
  });

  it('shows the refusal code verbatim', async () => {
    const client = createStubPlayerCommandClient({
      results: [result({ accepted: false, code: 'UNKNOWN_MARKET', detail: 'no market there' })],
    });
    render(<CommandPanel client={client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('command-location'), {
      target: { value: LOCATION_ID },
    });
    fireEvent.click(screen.getByTestId('command-submit'));

    await waitFor(() => {
      expect(screen.getByTestId('command-result').textContent).toContain('UNKNOWN_MARKET');
    });
    expect(screen.getByTestId('command-result').textContent).toContain('no market there');
  });

  it('refuses an out-of-range rate without calling the host', () => {
    const client = createStubPlayerCommandClient({ results: [result()] });
    render(<CommandPanel client={client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('command-location'), {
      target: { value: LOCATION_ID },
    });
    fireEvent.change(screen.getByTestId('command-tax-bp'), { target: { value: '20000' } });
    fireEvent.click(screen.getByTestId('command-submit'));

    expect(screen.getByTestId('command-failed').textContent).toContain('10000');
    expect(client.calls).toHaveLength(0);
  });

  it('orders a being with the chosen intent', async () => {
    const client = createStubPlayerCommandClient({
      results: [result({ kind: 'order_being' })],
    });
    render(<CommandPanel client={client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('command-kind'), { target: { value: 'order_being' } });
    fireEvent.change(screen.getByTestId('command-being'), { target: { value: BEING_ID } });
    fireEvent.change(screen.getByTestId('command-intent'), { target: { value: 'forage' } });
    fireEvent.click(screen.getByTestId('command-submit'));

    await waitFor(() => {
      expect(screen.getByTestId('command-result')).toBeTruthy();
    });
    expect(client.calls[0]?.request.being).toBe(BEING_ID);
    expect(client.calls[0]?.request.intent).toBe('forage');
  });
});
