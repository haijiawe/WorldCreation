/**
 * Field-by-field lock on the hand-written §4.3 DTO copy (`types.ts`).
 *
 * WHY: JOB-0006 §4.3.3 grants this one directory a hand-written DTO instead of the
 * generated `@worldcreation/contracts` bindings, on the condition that the copy is
 * pinned field by field. That is what this file does — every field name and its
 * wire type for all six DTOs — so a silent drift between `crates/app-api` and this
 * page is a failing test rather than a blank column at runtime.
 *
 * When the DTOs move into `contracts-gen` (see the closing condition at the top of
 * `types.ts`), this test is deleted together with the copy it guards: the
 * generated types then carry the same guarantee through `tsc`.
 */
import { describe, expect, it } from 'vitest';

import {
  FIELD_LOCKS,
  PLANET_KINDS,
  PLANET_LODS,
  PLANET_ROW_FIELDS,
  SPECTRAL_CLASSES,
  STAR_ROW_FIELDS,
  STAR_SYSTEM_ROW_FIELDS,
  UNIVERSE_MAP_PAGE_FIELDS,
  UNIVERSE_MAP_REQUEST_FIELDS,
  UNIVERSE_TOTALS_FIELDS,
} from './types';

describe('star-map DTO copy (§4.3.1)', () => {
  /**
   * The request triple. `universe_seed` is text because a u64 does not survive a
   * JS number; `cursor`/`limit` are nullable because both are plain `Option`s.
   */
  it('locks the universe_map request fields and their wire types', () => {
    expect(UNIVERSE_MAP_REQUEST_FIELDS).toEqual({
      universe_seed: 'string',
      cursor: 'string | null',
      limit: 'number | null',
    });
    expect(Object.keys(UNIVERSE_MAP_REQUEST_FIELDS).sort()).toEqual([
      'cursor',
      'limit',
      'universe_seed',
    ]);
  });

  it('locks the universe totals fields and their wire types', () => {
    expect(UNIVERSE_TOTALS_FIELDS).toEqual({
      systems: 'number',
      planets: 'number',
      full: 'number',
      reduced: 'number',
      aggregate: 'number',
    });
  });

  it('locks the star row fields and their wire types', () => {
    expect(STAR_ROW_FIELDS).toEqual({
      name: 'string',
      spectral_class: 'string',
      luminosity_milli: 'number',
      age_gyr_milli: 'number',
    });
  });

  /**
   * The planet row is the one that must never grow a `detail`: §4.3.2 keeps the
   * whole `WorldOutput` off IPC. The key list is asserted verbatim so an added
   * field fails here, not in a payload-size surprise later.
   */
  it('locks the planet row fields and their wire types, with no detail field', () => {
    expect(PLANET_ROW_FIELDS).toEqual({
      planet_id: 'string',
      name: 'string',
      orbit_index: 'number',
      lod: 'string',
      kind: 'string',
      mean_temperature_milli_c: 'number',
      mass_earth_milli: 'number',
      has_life: 'boolean',
    });
    expect(Object.keys(PLANET_ROW_FIELDS).sort()).toEqual([
      'has_life',
      'kind',
      'lod',
      'mass_earth_milli',
      'mean_temperature_milli_c',
      'name',
      'orbit_index',
      'planet_id',
    ]);
    expect(Object.keys(PLANET_ROW_FIELDS)).not.toContain('detail');
  });

  it('locks the system row fields and their wire types', () => {
    expect(STAR_SYSTEM_ROW_FIELDS).toEqual({
      system_index: 'number',
      world_seed: 'string',
      star: 'StarRow',
      planets: 'PlanetRow[]',
    });
  });

  it('locks the page fields and their wire types', () => {
    expect(UNIVERSE_MAP_PAGE_FIELDS).toEqual({
      universe_seed: 'string',
      generator_version: 'number',
      dataset_version: 'number',
      totals: 'UniverseTotals',
      systems: 'StarSystemRow[]',
      next_cursor: 'string | null',
      truncated_planets: 'number',
    });
    expect(Object.keys(UNIVERSE_MAP_PAGE_FIELDS).sort()).toEqual([
      'dataset_version',
      'generator_version',
      'next_cursor',
      'systems',
      'totals',
      'truncated_planets',
      'universe_seed',
    ]);
  });

  /** The compile-time `AssertSameKeys` proofs must all be `true`. */
  it('keeps every interface and its field map in agreement', () => {
    expect(FIELD_LOCKS).toEqual([true, true, true, true, true, true]);
  });

  /** The three frozen string sets the page renders and the client validates. */
  it('freezes the lod, kind and spectral-class vocabularies', () => {
    expect(PLANET_LODS).toEqual(['full', 'reduced', 'aggregate']);
    expect(PLANET_KINDS).toEqual(['rocky', 'gas_giant', 'ice', 'ocean', 'barren']);
    expect(SPECTRAL_CLASSES).toEqual(['O', 'B', 'A', 'F', 'G', 'K', 'M']);
  });
});