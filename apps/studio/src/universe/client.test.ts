/**
 * Contract guard for the star-map adapter (JOB-0006 §4.3).
 *
 * Three things are pinned here:
 *
 * 1. the WIRE SHAPE — `invoke('universe_map', { universe_seed, cursor, limit })`
 *    in snake_case, with `null` for an absent cursor/limit, and the page echoed
 *    back for the requested seed;
 * 2. the DECODER — every rule §4.3.1 freezes is enforced against a payload that is
 *    wrong in exactly one way, including the one that matters most for this view:
 *    `mean_temperature_milli_c` must arrive as the exact `Fixed` Q20 integer, not
 *    as a rounded float, and no `detail` is ever expected;
 * 3. the REQUEST GUARD — "0", blanks, a `+`, a leading zero, an unknown cursor and
 *    an out-of-range limit never reach the transport.
 *
 * The mock client is covered too, because the page tests page through it: it must
 * page exactly like the backend (cursor `s<index>`, `null` on the last page even
 * when it is exactly full).
 *
 * Fixtures are built by hand on purpose — this directory's DTOs are a documented
 * hand-written copy (§4.3.3), so a fixture that imported the generator's types
 * would not prove the copy is right.
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  createMockUniverseMapClient,
  createTauriUniverseClient,
  parseUniverseMapPage,
  UNIVERSE_MAP_COMMAND,
  UniverseDecodeError,
  UniverseRequestError,
} from './client';
import type { PlanetRow, StarSystemRow, UniverseMapPage } from './types';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

/** 26-char uppercase base32, the wire format of an entity id (§5.3.1). */
const PLANET_A = 'PLTAAAAAAAAAAAAAAAAAAAAAAA';
const PLANET_B = 'PLTBBBBBBBBBBBBBBBBBBBBBBB';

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
    star: { name: `恒星${index}`, spectral_class: 'G', luminosity_milli: 1000, age_gyr_milli: 4600 },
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

beforeEach(() => {
  invokeMock.mockReset();
});

describe('universe_map request (§4.3.1)', () => {
  it('invokes the command with the frozen snake_case request', async () => {
    invokeMock.mockResolvedValue(page({ universe_seed: '7', next_cursor: 's2' }));

    const client = createTauriUniverseClient();
    const result = await client.loadUniverseMap({ universeSeed: '7', cursor: 's2', limit: 4 });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith(UNIVERSE_MAP_COMMAND, {
      universe_seed: '7',
      cursor: 's2',
      limit: 4,
    });
    expect(result.next_cursor).toBe('s2');
  });

  it('sends null for an absent cursor and limit instead of omitting them', async () => {
    invokeMock.mockResolvedValue(page({ universe_seed: '7' }));

    await createTauriUniverseClient().loadUniverseMap({ universeSeed: '7' });

    expect(invokeMock).toHaveBeenCalledWith(UNIVERSE_MAP_COMMAND, {
      universe_seed: '7',
      cursor: null,
      limit: null,
    });
  });

  it('refuses a zero, signed, padded or non-decimal seed without touching the transport', async () => {
    const client = createTauriUniverseClient();

    for (const seed of ['0', '', ' 7', '7 ', '+7', '-7', '07', '7.0', '0x10', '1e3', 'abc']) {
      await expect(client.loadUniverseMap({ universeSeed: seed })).rejects.toBeInstanceOf(
        UniverseRequestError,
      );
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('refuses a limit outside 1..=64 and a cursor it did not mint', async () => {
    const client = createTauriUniverseClient();

    for (const limit of [0, 65, 1.5, -1]) {
      await expect(client.loadUniverseMap({ universeSeed: '7', limit })).rejects.toBeInstanceOf(
        UniverseRequestError,
      );
    }
    for (const cursor of ['0', 's0', 's01', 's-1', 'x1', '1', 's1x']) {
      await expect(client.loadUniverseMap({ universeSeed: '7', cursor })).rejects.toBeInstanceOf(
        UniverseRequestError,
      );
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('rejects a page that echoes a different seed than the one requested', async () => {
    invokeMock.mockResolvedValue(page({ universe_seed: '8' }));

    await expect(
      createTauriUniverseClient().loadUniverseMap({ universeSeed: '7' }),
    ).rejects.toBeInstanceOf(UniverseDecodeError);
  });
});

describe('universe_map decoding (§4.3.1)', () => {
  it('accepts the frozen page shape and keeps every field verbatim', () => {
    const wire = page();

    expect(parseUniverseMapPage(wire)).toEqual(wire);
  });

  it('keeps the Q20 raw temperature as an exact integer', () => {
    // 3.5 °C in Q20: 3.5 × 2^20 = 3670016. A float conversion would send 3.5.
    const raw = 3_670_016;
    const decoded = parseUniverseMapPage(page({ systems: [system(0, [planet({ mean_temperature_milli_c: raw })])] }));

    expect(decoded.systems[0]?.planets[0]?.mean_temperature_milli_c).toBe(raw);
  });

  it('rejects a temperature that arrived as a rounded float', () => {
    const wire = page({ systems: [system(0, [planet({ mean_temperature_milli_c: 3.5 })])] });

    expect(() => parseUniverseMapPage(wire)).toThrow(/exact integer/);
  });

  it('rejects a universe seed or world seed that arrived as a number', () => {
    expect(() =>
      parseUniverseMapPage({ ...page(), universe_seed: 7 }),
    ).toThrow(/universe_seed must be a u64 decimal string/);

    const badWorldSeed = page({ systems: [{ ...system(0), world_seed: 1000 as unknown as string }] });
    expect(() => parseUniverseMapPage(badWorldSeed)).toThrow(/world_seed must be a u64 decimal string/);
  });

  it('requires next_cursor to be present and null rather than omitted', () => {
    const wire = page();
    const withoutCursor: Record<string, unknown> = { ...wire };
    delete withoutCursor['next_cursor'];

    expect(() => parseUniverseMapPage(withoutCursor)).toThrow(/must be present and null/);
  });

  it('rejects a cursor that is not "s<positive decimal>"', () => {
    expect(() => parseUniverseMapPage(page({ next_cursor: 'p2' }))).toThrow(/must be null or "s/);
    expect(() => parseUniverseMapPage(page({ next_cursor: 's0' }))).toThrow(/must be null or "s/);
    expect(() => parseUniverseMapPage(page({ next_cursor: 's02' }))).toThrow(/must be null or "s/);
  });

  it('rejects lod, kind and spectral_class outside their frozen sets', () => {
    expect(() =>
      parseUniverseMapPage(page({ systems: [system(0, [planet({ lod: 'partial' })])] })),
    ).toThrow(/lod must be one of/);
    expect(() =>
      parseUniverseMapPage(page({ systems: [system(0, [planet({ kind: 'lava' })])] })),
    ).toThrow(/kind must be one of/);
    expect(() =>
      parseUniverseMapPage(
        page({ systems: [{ ...system(0), star: { ...system(0).star, spectral_class: 'X' } }] }),
      ),
    ).toThrow(/spectral_class must be one of/);
  });

  it('rejects a page whose systems skip an index or repeat it', () => {
    expect(() => parseUniverseMapPage(page({ systems: [system(0), system(2)] }))).toThrow(
      /ascending and contiguous/,
    );
    expect(() => parseUniverseMapPage(page({ systems: [system(0), system(0)] }))).toThrow(
      /ascending and contiguous/,
    );
  });

  it('rejects planets that are not in ascending orbit_index', () => {
    const wire = page({
      systems: [
        system(0, [
          planet({ planet_id: PLANET_A, orbit_index: 3 }),
          planet({ planet_id: PLANET_B, orbit_index: 3 }),
        ]),
      ],
    });

    expect(() => parseUniverseMapPage(wire)).toThrow(/ascending orbit_index/);
  });

  it('rejects a payload without totals, systems or truncated_planets', () => {
    expect(() => parseUniverseMapPage({ ...page(), totals: null })).toThrow(/totals must be an object/);
    expect(() => parseUniverseMapPage({ ...page(), systems: 'none' })).toThrow(
      /systems must be an array/,
    );
    expect(() => parseUniverseMapPage({ ...page(), truncated_planets: -1 })).toThrow(
      /truncated_planets must be a non-negative integer/,
    );
  });

  it('rejects a planet id that is empty text', () => {
    expect(() =>
      parseUniverseMapPage(page({ systems: [system(0, [planet({ planet_id: '   ' })])] })),
    ).toThrow(/planet_id must be a non-empty id/);
  });
});

describe('mock star-map client', () => {
  const systems = [system(0), system(1), system(2)];

  it('pages exactly like the backend and ends with a null cursor', async () => {
    const client = createMockUniverseMapClient({ universeSeed: '7', systems });

    const first = await client.loadUniverseMap({ universeSeed: '7', limit: 2 });
    expect(first.systems.map((entry) => entry.system_index)).toEqual([0, 1]);
    expect(first.next_cursor).toBe('s2');

    const second = await client.loadUniverseMap({ universeSeed: '7', cursor: 's2', limit: 2 });
    expect(second.systems.map((entry) => entry.system_index)).toEqual([2]);
    expect(second.next_cursor).toBeNull();
  });

  it('reports a null cursor when the last page is exactly full', async () => {
    const client = createMockUniverseMapClient({ universeSeed: '7', systems });

    const pageOne = await client.loadUniverseMap({ universeSeed: '7', limit: 3 });

    expect(pageOne.systems).toHaveLength(3);
    expect(pageOne.next_cursor).toBeNull();
  });

  it('counts totals over the whole universe, not the page', async () => {
    const client = createMockUniverseMapClient({ universeSeed: '7', systems });

    const firstPage = await client.loadUniverseMap({ universeSeed: '7', limit: 1 });

    expect(firstPage.systems).toHaveLength(1);
    expect(firstPage.totals.systems).toBe(3);
    expect(firstPage.totals.planets).toBe(3);
    expect(firstPage.totals.full).toBe(3);
  });

  it('refuses a seed it does not serve and a cursor past the end', async () => {
    const client = createMockUniverseMapClient({ universeSeed: '7', systems });

    await expect(client.loadUniverseMap({ universeSeed: '8' })).rejects.toBeInstanceOf(
      UniverseDecodeError,
    );
    await expect(
      client.loadUniverseMap({ universeSeed: '7', cursor: 's9' }),
    ).rejects.toBeInstanceOf(UniverseRequestError);
  });
});