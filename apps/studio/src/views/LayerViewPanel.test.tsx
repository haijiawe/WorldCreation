/**
 * Container behaviour: one layer at a time, a visible error that drops the stale
 * table, the current world id on the wire, and a hint (not a broken panel) when
 * no world is selected.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { PoliticsView } from '@worldcreation/contracts';

import { LayerViewPanel } from './LayerViewPanel';
import { createStubLayerViewClient, type LayerViewClient, type LayerViewOptions } from './client';
import { WORLD_ID, coverage, layerViewDto } from './fixtures';

function fixtureClient(): LayerViewClient {
  return createStubLayerViewClient({
    worldId: WORLD_ID,
    views: {
      politics: layerViewDto('politics'),
      military: layerViewDto('military'),
      exploration: layerViewDto('exploration'),
      stage: layerViewDto('stage'),
      industry: layerViewDto('industry'),
      culture: layerViewDto('culture'),
    },
  });
}

describe('LayerViewPanel', () => {
  it('shows a loading state while the first layer is in flight', () => {
    const client: LayerViewClient = { layerView: () => new Promise(() => {}) };
    render(<LayerViewPanel client={client} worldId={WORLD_ID} />);
    expect(screen.getByTestId('layer-view-loading')).toBeTruthy();
  });

  it('renders the politics layer once the answer arrives', async () => {
    render(<LayerViewPanel client={fixtureClient()} worldId={WORLD_ID} />);
    await waitFor(() => {
      expect(screen.getByTestId('layer-politics')).toBeTruthy();
    });
    expect(screen.getByTestId('layer-coverage').getAttribute('data-verdict')).toBe('complete');
    expect(screen.getByTestId('layer-view-tick').textContent).toContain('412');
  });

  it('switches to another layer when its tab is picked', async () => {
    render(<LayerViewPanel client={fixtureClient()} worldId={WORLD_ID} />);
    await waitFor(() => {
      expect(screen.getByTestId('layer-politics')).toBeTruthy();
    });
    fireEvent.click(screen.getByTestId('layer-tab-military'));
    await waitFor(() => {
      expect(screen.getByTestId('layer-military')).toBeTruthy();
    });
    // The previous layer must not linger under the new tab label.
    expect(screen.queryByTestId('layer-politics')).toBeNull();
    expect(screen.getByTestId('layer-tab-military').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('layer-tab-politics').getAttribute('aria-selected')).toBe('false');
  });

  it('asks for the current world id and the selected layer', async () => {
    const calls: LayerViewOptions[] = [];
    const inner = fixtureClient();
    // Record first, then delegate. Spreading over the stub (`{ ...stub, layerView }`)
    // would let the replaced method win and the recorder would never run.
    const recording: LayerViewClient = {
      async layerView(options) {
        calls.push(options);
        return inner.layerView(options);
      },
    };
    render(<LayerViewPanel client={recording} worldId={WORLD_ID} />);
    await waitFor(() => {
      expect(calls.length).toBe(1);
    });
    expect(calls[0]).toEqual({ worldId: WORLD_ID, layer: 'politics' });
  });

  it('shows an error and drops the stale table when a reload fails', async () => {
    let broken = false;
    const inner = fixtureClient();
    const flaky: LayerViewClient = {
      async layerView(options) {
        if (broken) {
          throw {
            code: 'INTERNAL',
            message: 'layer store unavailable',
            details: {},
            correlation_id: 'corr-layer-view-1',
          };
        }
        return inner.layerView(options);
      },
    };
    render(<LayerViewPanel client={flaky} worldId={WORLD_ID} />);
    await waitFor(() => {
      expect(screen.getByTestId('layer-politics')).toBeTruthy();
    });

    broken = true;
    fireEvent.click(screen.getByTestId('layer-view-reload'));

    await waitFor(() => {
      expect(screen.getByTestId('layer-view-error')).toBeTruthy();
    });
    // Nothing from the previous answer may survive: no table, no verdict line.
    expect(screen.queryByTestId('layer-politics')).toBeNull();
    expect(screen.queryByTestId('layer-coverage')).toBeNull();
    expect(screen.getByTestId('layer-view-error-code').textContent ?? '').not.toBe('');
    expect(screen.getByTestId('layer-view-error-correlation').textContent ?? '').not.toBe('');
  });

  it('maps a rejected request to INVALID_ARGUMENT instead of a generic failure', async () => {
    const client: LayerViewClient = {
      layerView: async () => {
        throw {
          code: 'INVALID_ARGUMENT',
          message: 'unknown layer',
          details: { reason: 'unknown-layer' },
          correlation_id: 'corr-layer-view-2',
        };
      },
    };
    render(<LayerViewPanel client={client} worldId={WORLD_ID} />);
    await waitFor(() => {
      expect(screen.getByTestId('layer-view-error')).toBeTruthy();
    });
    expect(screen.getByTestId('layer-view-error-code').textContent).toContain('INVALID');
  });

  it('shows a hint and never calls the client when no world is selected', () => {
    let calls = 0;
    const client: LayerViewClient = {
      async layerView(options) {
        calls += 1;
        return fixtureClient().layerView(options);
      },
    };
    render(<LayerViewPanel client={client} worldId={null} />);
    expect(screen.getByTestId('layer-view-no-world')).toBeTruthy();
    expect(screen.queryByTestId('layer-tabs')).toBeNull();
    expect(calls).toBe(0);
  });

  it('passes 去看诊断页 through to the empty layer instead of routing itself', async () => {
    const inner = fixtureClient();
    // 一个“世界还没发生这一层的事”的回答：facts 一条都没匹配上。
    const nothingYet = coverage({ facts_matched: 0, facts_decoded: 0 });
    const emptyClient: LayerViewClient = {
      async layerView(options) {
        const dto = await inner.layerView(options);
        const view = { ...(dto.view as PoliticsView), coverage: nothingYet };
        return { ...dto, coverage: nothingYet, view };
      },
    };
    const onOpenDiagnostics = vi.fn();
    render(
      <LayerViewPanel
        client={emptyClient}
        worldId={WORLD_ID}
        onOpenDiagnostics={onOpenDiagnostics}
      />,
    );
    await waitFor(() => {
      expect(screen.getByTestId('layer-politics-no-facts')).toBeTruthy();
    });
    fireEvent.click(screen.getByTestId('layer-politics-open-diagnostics'));
    // 面板只把“我想去诊断页”交出去，自己不跳转。
    expect(onOpenDiagnostics).toHaveBeenCalledTimes(1);
  });
});
