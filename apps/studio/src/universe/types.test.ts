/**
 * 对手写 §4.3 DTO 副本（`types.ts`）的逐字段锁定。
 *
 * 缘由：JOB-0006 §4.3.3 准许这一个目录使用手写 DTO，而不是
 * 生成的 `@worldcreation/contracts` 绑定，条件是该副本
 * 逐字段被钉住。本文件做的正是这件事——六个 DTO 的每个字段名及其
 * 线上类型——于是 `crates/app-api` 与本页面之间的静默漂移
 * 会成为失败的测试，而不是运行时的空白列。
 *
 * 当这些 DTO 迁入 `contracts-gen` 时（见
 * `types.ts` 顶部的收尾条件），本测试连同它所守卫的副本一并删除：
 * 生成的类型届时通过 `tsc` 承载同样的保证。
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
   * 请求三元组。`universe_seed` 是文本，因为 u64 无法完好地穿过
   * JS number；`cursor`/`limit` 可为 null，因为两者都是普通的 `Option`。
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
   * 行星行是最不能长出 `detail` 的那一行：§4.3.2 让整个
   * `WorldOutput` 不进入 IPC。键列表被逐字断言，这样新增的
   * 字段会在这里失败，而不是日后在 payload 尺寸上出意外。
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

  /** 编译期 `AssertSameKeys` 证明必须全部为 `true`。 */
  it('keeps every interface and its field map in agreement', () => {
    expect(FIELD_LOCKS).toEqual([true, true, true, true, true, true]);
  });

  /*页面渲染、客户端校验的三组冻结字符串集合。 */
  it('freezes the lod, kind and spectral-class vocabularies', () => {
    expect(PLANET_LODS).toEqual(['full', 'reduced', 'aggregate']);
    expect(PLANET_KINDS).toEqual(['rocky', 'gas_giant', 'ice', 'ocean', 'barren']);
    expect(SPECTRAL_CLASSES).toEqual(['O', 'B', 'A', 'F', 'G', 'K', 'M']);
  });
});