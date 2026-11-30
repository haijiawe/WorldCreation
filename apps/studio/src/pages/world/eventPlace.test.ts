/**
 * 地点筛选的纯函数测试（JOB-0088）。
 *
 * 钉住两件事：①「这一区的事」必须同时含区域自己与区内每个地点（否则读者点了区名却
 * 看不到区里城中的交易）；②`place_id` 为 null 的事件在任何筛选下都不出现——把它塞进
 * 「这一区的事」是编造归属。
 */
import { describe, expect, it } from 'vitest';
import type { EventRow, LocationRow, RegionRow } from '@worldcreation/contracts';
import {
  filterEventsByPlace,
  placeFilterForLocation,
  placeFilterForRegion,
  type EventPlaceFilter,
} from './eventPlace';

const REGION_A = 'REGIONAAAAAAAAAAAAAAAAAA';
const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';
const LOC_A = 'LOCATIONAAAAAAAAAAAAAAAA';
const LOC_B = 'LOCATIONBBBBBBBBBBBBBBBB';
const LOC_OUTSIDE = 'LOCATIONCCCCCCCCCCCCCCCC';

function region(overrides: Partial<RegionRow> = {}): RegionRow {
  return {
    id: REGION_A,
    name: '河谷',
    climate_code: 3,
    food_capacity_g: 1_000n,
    x: 0,
    y: 0,
    location_count: 2,
    alive_beings: 4,
    ...overrides,
  };
}

function location(overrides: Partial<LocationRow> = {}): LocationRow {
  return {
    id: LOC_A,
    region: REGION_A,
    region_name: '河谷',
    name: '渡口',
    food_stock_g: 10n,
    food_capacity_g: 100n,
    regen_per_tick_g: 1n,
    alive_beings: 2,
    seats: 8,
    has_market: true,
    chartered_at: '3',
    city: null,
    city_name: null,
    ...overrides,
  };
}

function event(overrides: Partial<EventRow> = {}): EventRow {
  return {
    sequence: '1',
    tick: '7',
    kind: 'being.contact',
    subject_id: LOC_A,
    place_id: LOC_A,
    place_name: '渡口',
    summary: 'being.contact',
    ...overrides,
  };
}

describe('placeFilterForRegion', () => {
  it('包含区域自己与区内每个地点，不含外区地点', () => {
    const filter = placeFilterForRegion(region(), [
      location(),
      location({ id: LOC_B, name: '哨所' }),
      location({ id: LOC_OUTSIDE, region: REGION_B, region_name: '北坡', name: '远处' }),
    ], '河谷');

    expect(filter.ids).toEqual([REGION_A, LOC_A, LOC_B]);
    expect(filter.label).toBe('河谷');
    expect(filter.ids).not.toContain(LOC_OUTSIDE);
  });
});

describe('placeFilterForLocation', () => {
  it('只含它自己', () => {
    const filter = placeFilterForLocation(location(), '渡口');
    expect(filter.ids).toEqual([LOC_A]);
    expect(filter.label).toBe('渡口');
  });
});

describe('filterEventsByPlace', () => {
  const events = [
    event({ sequence: '1', place_id: LOC_A }),
    event({ sequence: '2', place_id: REGION_A }),
    event({ sequence: '3', place_id: LOC_B }),
    // 与地点无关（place_id 为 null）：不属于任何地点。
    event({ sequence: '4', place_id: null, place_name: null }),
    // 地点不在这一页（外区）。
    event({ sequence: '5', place_id: LOC_OUTSIDE }),
  ];

  it('filter 为 null 时原样返回同一个引用', () => {
    expect(filterEventsByPlace(events, null)).toBe(events);
  });

  it('按一组 id 过滤，顺序不变', () => {
    const filter: EventPlaceFilter = { ids: [LOC_A, REGION_A], label: '河谷' };
    expect(filterEventsByPlace(events, filter).map((row) => row.sequence)).toEqual(['1', '2']);
  });

  it('place_id 为 null 的事件在任何筛选下都不出现', () => {
    const everything: EventPlaceFilter = {
      ids: [LOC_A, REGION_A, LOC_B, LOC_OUTSIDE],
      label: '全部',
    };
    const kept = filterEventsByPlace(events, everything).map((row) => row.sequence);
    expect(kept).toEqual(['1', '2', '3', '5']);
    expect(kept).not.toContain('4');
  });

  it('空 ids 筛出空数组，而不是全部', () => {
    expect(filterEventsByPlace(events, { ids: [], label: '无' })).toEqual([]);
  });
});
