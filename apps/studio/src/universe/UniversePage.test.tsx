/**
 * Behaviour of the read-only star-map page (§4.3.3).
 *
 * The tests fall into three groups, matching what the page promises:
 *
 * 1. THE FIVE STATES. Loading, empty, ready, error and backpressure are each
 *    reachable, and "这个种子没有系统" is an empty state — not a failure — because a
 *    seed with no systems is a legal universe, not a broken query
 *    (`docs/07-studio-ui-and-projection.md` §3).
 * 2. WHAT THE STRIP SHOWS. `kind`, `lod` and `has_life` must all be visible
 *    without relying on colour alone, and the exact Q20 raw temperature must
 *    survive into the DOM even though the chip also prints a human °C.
 * 3. PAGING. "加载更多" asks for exactly one page, using only the `next_cursor` the
 *    previous page returned, and stops at the end instead of looping.
 *
 * The stub client here is hand-written, not `createMockUniverseMapClient`, so the
 * page's own paging/cursor discipline is what is being observed — a mock that
 * paged on its own would hide a page that never passed the cursor through.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { UniversePage } from './UniversePage';
import type { UniverseMapClient, UniverseMapOptions } from './client';
import type { PlanetRow, StarSystemRow, UniverseMapPage } from './types';

const PLANET_A = 'PLTAAAAAAAAAAAAAAAAAAAAAAA';
const PLANET_B = 'PLTBBBBBBBBBBBBBBBBBBBBBBB';
const PLANET_C = 'PLTCCCCCCCCCCCCCCCCCCCCCCC';
const PLANET_D = 'PLTDDDDDDDDDDDDDDDDDDDDDDD';

function planet(overrides: Partial<PlanetRow> = {}): PlanetRow {
  return {
    planet_id: PLANET_A,
    name: '岩原',
    orbit_index: 0,
    lod: 'full',
    kind: 'rocky',
    mean_temperature_milli_c: 3_145_728,
    mass_earth_milli: 1000,
    has_life: false,
    ...overrides,
  };
}

function system(index: number, planets: PlanetRow[] = [planet()]): StarSystemRow {
  return {
    system_index: index,
    world_seed: String(1000 + index),
    star: {
      name: `恒星${index}`,
      spectral_class: 'G',
      luminosity_milli: 1000,
      age_gyr_milli: 4600,
    },
    planets,
  };
}

function page(overrides: Partial<UniverseMapPage> = {}): UniverseMapPage {
  return {
    universe_seed: '7',
    generator_version: 1,
    dataset_version: 1,
    totals: { systems: 1, planets: 1, full: 1, reduced: 0, aggregate: 0 },
    systems: [system(0)],
    next_cursor: null,
    truncated_planets: 0,
    ...overrides,
  };
}

/** A client that answers from a script and records every request it received. */
function scriptedClient(
  responder: (options: UniverseMapOptions) => Promise<UniverseMapPage>,
): UniverseMapClient & { readonly calls: UniverseMapOptions[] } {
  const calls: UniverseMapOptions[] = [];
  return {
    calls,
    loadUniverseMap(options) {
      calls.push(options);
      return responder(options);
    },
  };
}

describe('star-map page states', () => {
  it('shows the loading state while the first page is in flight', () => {
    render(<UniversePage client={scriptedClient(() => new Promise(() => {}))} />);

    expect(screen.getByTestId('universe-map-loading')).toBeTruthy();
  });

  it('treats a universe with no systems as empty, not as an error', async () => {
    const client = scriptedClient(async () =>
      page({ systems: [], totals: { systems: 0, planets: 0, full: 0, reduced: 0, aggregate: 0 } }),
    );

    render(<UniversePage client={client} />);

    expect(await screen.findByTestId('universe-map-empty')).toBeTruthy();
    expect(screen.queryByTestId('universe-map-error')).toBeNull();
    expect(screen.queryByTestId('universe-systems')).toBeNull();
  });

  it('renders one row per system with its star, spectral class and planet strip', async () => {
    const client = scriptedClient(async () =>
      page({
        totals: { systems: 2, planets: 2, full: 2, reduced: 0, aggregate: 0 },
        systems: [system(0), system(1, [planet({ planet_id: PLANET_B })])],
      }),
    );

    render(<UniversePage client={client} />);

    expect(await screen.findByTestId('system-row-0')).toBeTruthy();
    expect(screen.getByTestId('system-row-1')).toBeTruthy();
    expect(screen.getByTestId('system-star-0').textContent).toContain('恒星0');
    expect(screen.getByTestId('system-spectral-0').textContent).toContain('G');
    expect(screen.getByTestId('system-world-seed-0').textContent).toContain('1000');
    expect(screen.getByTestId('system-planets-0')).toBeTruthy();
    expect(screen.getByTestId(`planet-${PLANET_B}`)).toBeTruthy();
    expect(screen.getByTestId('universe-total-systems').textContent).toBe('2');
  });

  it('carries kind and lod onto the chip as classes and data attributes', async () => {
    const client = scriptedClient(async () =>
      page({
        systems: [
          system(0, [
            planet({ planet_id: PLANET_A, kind: 'gas_giant', lod: 'aggregate' }),
            planet({ planet_id: PLANET_B, kind: 'ocean', lod: 'reduced' }),
          ]),
        ],
      }),
    );

    render(<UniversePage client={client} />);

    const gas = await screen.findByTestId(`planet-${PLANET_A}`);
    // 行星现在是 SVG 节点：SVG 元素上的 `className` 是 `SVGAnimatedString` 而不是字符串，
    // 所以改读同一个类名属性（`getAttribute('class')`），断言强度不变。
    expect(gas.getAttribute('class')).toContain('planet-chip--gas_giant');
    expect(gas.getAttribute('class')).toContain('planet-chip--lod-aggregate');
    expect(gas.getAttribute('data-kind')).toBe('gas_giant');
    expect(gas.getAttribute('data-lod')).toBe('aggregate');

    const ocean = screen.getByTestId(`planet-${PLANET_B}`);
    expect(ocean.getAttribute('class')).toContain('planet-chip--ocean');
    expect(ocean.getAttribute('class')).toContain('planet-chip--lod-reduced');
  });

  it('marks life in text and keeps the exact Q20 raw temperature on the chip', async () => {
    const raw = 3_670_016; // exactly 3.5 °C, and not representable as whole °C
    const client = scriptedClient(async () =>
      page({ systems: [system(0, [planet({ has_life: true, mean_temperature_milli_c: raw })])] }),
    );

    render(<UniversePage client={client} />);

    const chip = await screen.findByTestId(`planet-${PLANET_A}`);
    expect(chip.getAttribute('data-has-life')).toBe('true');
    expect(chip.getAttribute('data-raw-temperature-milli-c')).toBe(String(raw));
    expect(screen.getByTestId(`planet-life-${PLANET_A}`).textContent).toBe('有生命');
    // The displayed °C is a derivation, never the stored value.
    expect(chip.textContent).toContain('3.50 °C');
  });

  it('shows no life marker for a planet without life', async () => {
    render(<UniversePage client={scriptedClient(async () => page())} />);

    const chip = await screen.findByTestId(`planet-${PLANET_A}`);
    expect(chip.getAttribute('data-has-life')).toBe('false');
    expect(screen.queryByTestId(`planet-life-${PLANET_A}`)).toBeNull();
  });

  it('surfaces truncated_planets as a visible notice', async () => {
    const client = scriptedClient(async () => page({ truncated_planets: 2 }));

    render(<UniversePage client={client} />);

    const notice = await screen.findByTestId('universe-truncated');
    expect(notice.textContent).toContain('2');
    expect(notice.getAttribute('role')).toBe('status');
  });

  it('renders the failure card with the backend error code', async () => {
    const client = scriptedClient(async () => {
      throw { code: 'INVALID_ARGUMENT', message: 'bad seed', correlation_id: 'corr-42' };
    });

    render(<UniversePage client={client} />);

    expect(await screen.findByTestId('universe-map-error')).toBeTruthy();
    expect(screen.getByTestId('universe-map-error-code').textContent).toContain('INVALID_ARGUMENT');
    expect(screen.getByTestId('universe-map-error-correlation').textContent).toContain('corr-42');
  });

  it('gives backpressure its own card instead of the generic failure', async () => {
    const client = scriptedClient(async () => {
      throw { code: 'BACKPRESSURE', message: 'slow down', correlation_id: 'corr-7' };
    });

    render(<UniversePage client={client} />);

    expect(await screen.findByTestId('universe-map-backpressure')).toBeTruthy();
    expect(screen.queryByTestId('universe-map-error')).toBeNull();
  });

  it('has no jump-to-planet control and loads no planet detail', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    expect(screen.queryByRole('button', { name: /跳到|打开|详情/ })).toBeNull();
    // One request, and its options carry no planet or detail key at all.
    expect(client.calls).toHaveLength(1);
    expect(Object.keys(client.calls[0] ?? {}).sort()).toEqual(['cursor', 'limit', 'universeSeed']);
  });
});

describe('star-map seed field', () => {
  it('queries the initial seed once', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    expect(client.calls).toHaveLength(1);
    expect(client.calls[0]?.universeSeed).toBe('7');
  });

  it('refuses a zero seed with a visible message and never sends it', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    fireEvent.change(screen.getByTestId('universe-seed-input'), { target: { value: '0' } });
    fireEvent.submit(screen.getByTestId('universe-seed-form'));

    expect(screen.getByTestId('universe-seed-field-error')).toBeTruthy();
    expect(client.calls).toHaveLength(1);
    expect(client.calls[0]?.universeSeed).toBe('7');
  });

  it('refuses surrounding whitespace instead of trimming it away', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    fireEvent.change(screen.getByTestId('universe-seed-input'), { target: { value: ' 7 ' } });
    fireEvent.submit(screen.getByTestId('universe-seed-form'));

    expect(screen.getByTestId('universe-seed-field-error')).toBeTruthy();
    expect(client.calls).toHaveLength(1);
  });

  it('refuses a leading plus and a leading zero', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    const form = screen.getByTestId('universe-seed-form');
    const input = screen.getByTestId('universe-seed-input');

    for (const bad of ['+7', '07', '-7', '7.0', '']) {
      fireEvent.change(input, { target: { value: bad } });
      fireEvent.submit(form);
      expect(screen.getByTestId('universe-seed-field-error')).toBeTruthy();
    }
    expect(client.calls).toHaveLength(1);
  });

  it('restarts at the first page when the seed changes', async () => {
    const client = scriptedClient(async (options) =>
      options.universeSeed === '7'
        ? page({ universe_seed: '7', next_cursor: 's1' })
        : page({ universe_seed: '8', systems: [system(0, [planet({ planet_id: PLANET_C })])] }),
    );

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    fireEvent.change(screen.getByTestId('universe-seed-input'), { target: { value: '8' } });
    fireEvent.submit(screen.getByTestId('universe-seed-form'));

    expect(await screen.findByTestId(`planet-${PLANET_C}`)).toBeTruthy();
    expect(client.calls.at(-1)?.universeSeed).toBe('8');
    // A seed change is a fresh read: it must not carry the old cursor over.
    expect(client.calls.at(-1)?.cursor).toBeNull();
    expect(screen.queryByTestId(`planet-${PLANET_A}`)).toBeNull();
  });
});

describe('star-map paging', () => {
  it('asks for the contract default limit and one page at a time', async () => {
    const client = scriptedClient(async () => page());

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    expect(client.calls[0]?.limit).toBe(16);
  });

  it('loads the next page through next_cursor and appends it', async () => {
    const client = scriptedClient(async (options) =>
      options.cursor === null
        ? page({
            totals: { systems: 3, planets: 3, full: 3, reduced: 0, aggregate: 0 },
            systems: [system(0), system(1)],
            next_cursor: 's2',
          })
        : page({
            totals: { systems: 3, planets: 3, full: 3, reduced: 0, aggregate: 0 },
            systems: [system(2, [planet({ planet_id: PLANET_D })])],
            next_cursor: null,
          }),
    );

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId('system-row-1');

    fireEvent.click(screen.getByTestId('universe-map-load-more'));

    expect(await screen.findByTestId('system-row-2')).toBeTruthy();
    // Appended, not replaced: the first page's systems are still on screen.
    expect(screen.getByTestId('system-row-0')).toBeTruthy();
    expect(screen.getByTestId('system-row-1')).toBeTruthy();
    expect(client.calls).toHaveLength(2);
    expect(client.calls[1]?.cursor).toBe('s2');
    // Exactly one page per click, and never more than the default limit.
    expect(client.calls[1]?.limit).toBe(16);
    expect(screen.getByTestId('universe-map-all-loaded')).toBeTruthy();
    expect(screen.queryByTestId('universe-map-load-more')).toBeNull();
  });

  it('stops offering more when the first page already ends the universe', async () => {
    const client = scriptedClient(async () => page({ next_cursor: null }));

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    expect(screen.getByTestId('universe-map-all-loaded')).toBeTruthy();
    expect(screen.queryByTestId('universe-map-load-more')).toBeNull();
    expect(client.calls).toHaveLength(1);
  });

  it('keeps the loaded systems when a later page fails', async () => {
    const client = scriptedClient(async (options) => {
      if (options.cursor === null) {
        return page({ systems: [system(0)], next_cursor: 's1' });
      }
      throw { code: 'STALE_REVISION', message: 'stale', correlation_id: 'corr-9' };
    });

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId('system-row-0');

    fireEvent.click(screen.getByTestId('universe-map-load-more'));

    expect(await screen.findByTestId('universe-map-stale')).toBeTruthy();
    // The systems that did load stay visible: a failed extension is not a blank page.
    expect(screen.getByTestId('system-row-0')).toBeTruthy();
  });

  it('does not re-request while a page is already in flight', async () => {
    let release: (value: UniverseMapPage) => void = () => {};
    const pending = new Promise<UniverseMapPage>((resolve) => {
      release = resolve;
    });
    const client = scriptedClient(async (options) =>
      options.cursor === null ? page({ next_cursor: 's1' }) : pending,
    );

    render(<UniversePage client={client} initialSeed="7" />);
    await screen.findByTestId('universe-map-load-more');

    const button = screen.getByTestId('universe-map-load-more');
    fireEvent.click(button);

    await waitFor(() => {
      expect(client.calls).toHaveLength(2);
    });
    // The button is disabled while the append is in flight, so a second click is a no-op.
    expect((screen.getByTestId('universe-map-load-more') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByTestId('universe-map-load-more'));
    expect(client.calls).toHaveLength(2);

    release(page({ systems: [system(1, [planet({ planet_id: PLANET_B })])], next_cursor: null }));
    expect(await screen.findByTestId('system-row-1')).toBeTruthy();
  });
});

describe('star-map page chrome', () => {
  it('names the page and its read-only projection in Chinese', async () => {
    render(<UniversePage client={scriptedClient(async () => page())} />);
    await screen.findByTestId(`planet-${PLANET_A}`);

    expect(screen.getByTestId('studio-universe')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('星图');
    expect(screen.getByTestId('universe-legend').textContent).toContain('lod');
  });
});