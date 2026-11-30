/**
 * 地图下钻的纯函数测试。
 *
 * 这些函数决定了「画面上的位置与连线到底代表什么」，所以钉的是语义：
 * 一处地点在任何层里都没有自己的坐标、一对区域之间只画一条线、端点查不到时
 * 只报数不猜位置。
 */
import { describe, expect, it } from 'vitest';

import type { LocationRow, RegionRow, RouteRow } from '@worldcreation/contracts';

import {
  MAP_LEVEL_WORLD,
  MAP_NODE_PAD,
  asLiteral,
  displayName,
  drillToLocation,
  drillToRegion,
  formatBp,
  groupRoutesByLocationPair,
  groupRoutesByRegionPair,
  indexRoutes,
  layoutRegionLocations,
  levelTrail,
  levelUp,
  nodeOf,
  routesOfLocation,
  routesOfRegion,
  type DrawableRoute,
} from './mapDrill';

const REGION_A = 'REGIONAAAAAAAAAAAAAAAAAAAA';
const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';
const LOC_A = 'LOCATIONAAAAAAAAAAAAAAAAAA';
const LOC_B = 'LOCATIONBBBBBBBBBBBBBBBBBB';
const LOC_C = 'LOCATIONCCCCCCCCCCCCCCCCCC';

function region(overrides: Partial<RegionRow> = {}): RegionRow {
  return {
    id: REGION_A,
    name: '河湾',
    climate_code: 3,
    food_capacity_g: 120_000n,
    x: 0,
    y: 0,
    location_count: 1,
    alive_beings: 4,
    ...overrides,
  };
}

function location(overrides: Partial<LocationRow> = {}): LocationRow {
  return {
    id: LOC_A,
    region: REGION_A,
    region_name: '河湾',
    name: 'alpha',
    food_stock_g: 900n,
    food_capacity_g: 2_000n,
    regen_per_tick_g: 10n,
    alive_beings: 3,
    seats: 6,
    has_market: true,
    chartered_at: '12',
    city: null,
    city_name: null,
    ...overrides,
  };
}

function route(overrides: Partial<RouteRow> = {}): RouteRow {
  return {
    route_id: '1',
    from: LOC_A,
    from_name: 'alpha',
    to: LOC_B,
    to_name: 'beta',
    safety: 3,
    kind: 'treaty',
    day: 5,
    ...overrides,
  };
}

function drawable(overrides: Partial<DrawableRoute> = {}): DrawableRoute {
  return {
    route: route(),
    fromLocation: LOC_A,
    toLocation: LOC_B,
    fromRegion: REGION_A,
    toRegion: REGION_B,
    ...overrides,
  };
}

describe('displayName', () => {
  it('去掉首尾空白；空名字退回 id 前六位', () => {
    expect(displayName('  渡口 ', LOC_A)).toBe('渡口');
    expect(displayName('', LOC_A)).toBe('LOCATI');
    expect(displayName('   ', LOC_A)).toBe('LOCATI');
  });
});

describe('levelTrail', () => {
  const regions = [region(), region({ id: REGION_B, name: '北坡' })];
  const locations = [location(), location({ id: LOC_B, region: REGION_B, name: '哨所' })];

  it('世界级只有一段', () => {
    expect(levelTrail(MAP_LEVEL_WORLD, regions, locations)).toEqual([
      { level: MAP_LEVEL_WORLD, label: '世界' },
    ]);
  });

  it('区域级两段；地点级三段', () => {
    const atRegion = levelTrail(drillToRegion(REGION_A), regions, locations);
    expect(atRegion.map((crumb) => crumb.label)).toEqual(['世界', '河湾']);
    const atLocation = levelTrail(drillToLocation(REGION_A, LOC_A), regions, locations);
    expect(atLocation.map((crumb) => crumb.label)).toEqual(['世界', '河湾', 'alpha']);
  });

  it('区域不在清单里时只留世界一段——面包屑不指一个不存在的节点', () => {
    expect(levelTrail(drillToRegion('GONE'), regions, locations)).toHaveLength(1);
  });

  it('地点找不到时停在区域，不把地点那段补成 id', () => {
    const trail = levelTrail(drillToLocation(REGION_A, 'GONE'), regions, locations);
    expect(trail.map((crumb) => crumb.label)).toEqual(['世界', '河湾']);
  });
});

describe('levelUp', () => {
  it('地点回区域、区域与世界回世界', () => {
    expect(levelUp(drillToLocation(REGION_A, LOC_A))).toEqual(drillToRegion(REGION_A));
    expect(levelUp(drillToRegion(REGION_A))).toEqual(MAP_LEVEL_WORLD);
    expect(levelUp(MAP_LEVEL_WORLD)).toBe(MAP_LEVEL_WORLD);
  });
});

describe('indexRoutes', () => {
  const locations = [
    location(),
    location({ id: LOC_B, region: REGION_B }),
    location({ id: LOC_C, region: REGION_B }),
  ];

  it('两端都能落地的才算可画，并带上各自所属的区域', () => {
    const index = indexRoutes([route()], locations);
    expect(index.unknownEnds).toBe(0);
    expect(index.selfJoins).toBe(0);
    expect(index.drawable).toHaveLength(1);
    expect(index.drawable[0]?.fromRegion).toBe(REGION_A);
    expect(index.drawable[0]?.toRegion).toBe(REGION_B);
  });

  it('端点查不到就计入 unknownEnds，不吸到最近的区域', () => {
    const index = indexRoutes([route({ to: 'UNKNOWN' })], locations);
    expect(index.drawable).toHaveLength(0);
    expect(index.unknownEnds).toBe(1);
  });

  it('from === to 单独计数，不画成一个点', () => {
    const index = indexRoutes([route({ to: LOC_A })], locations);
    expect(index.drawable).toHaveLength(0);
    expect(index.selfJoins).toBe(1);
  });

  it('路线端点带空白时先 trim 再查', () => {
    const index = indexRoutes([route({ from: ` ${LOC_A} ` })], locations);
    expect(index.drawable).toHaveLength(1);
    expect(index.drawable[0]?.fromLocation).toBe(LOC_A);
  });

  it('routesOfRegion 收任一端在这一区的，routesOfLocation 收任一端在这一地点的', () => {
    const index = indexRoutes(
      [route(), route({ route_id: '2', from: LOC_B, to: LOC_C, kind: 'voyage' })],
      locations,
    );
    expect(routesOfRegion(index, REGION_B)).toHaveLength(2);
    expect(routesOfRegion(index, REGION_A)).toHaveLength(1);
    expect(routesOfLocation(index, LOC_C)).toHaveLength(1);
    expect(routesOfLocation(index, LOC_A)).toHaveLength(1);
  });
});

describe('groupRoutesByRegionPair', () => {
  it('A→B 与 B→A 合成一条，记条数、门类去重排序、取最高安全', () => {
    const grouped = groupRoutesByRegionPair([
      drawable({ route: route({ kind: 'voyage', safety: 2 }) }),
      drawable({
        route: route({ route_id: '2', kind: 'treaty', safety: 5 }),
        fromLocation: LOC_B,
        toLocation: LOC_A,
        fromRegion: REGION_B,
        toRegion: REGION_A,
      }),
    ]);
    expect(grouped).toHaveLength(1);
    expect(grouped[0]).toMatchObject({
      fromRegion: REGION_A,
      toRegion: REGION_B,
      count: 2,
      kinds: ['treaty', 'voyage'],
      bestSafety: 5,
    });
  });

  it('顺序由 id 决定，同一份输入永远同一个顺序', () => {
    const input = [
      drawable({ fromRegion: REGION_B, toRegion: REGION_A }),
      drawable({ fromLocation: LOC_C, toLocation: LOC_B, fromRegion: REGION_A, toRegion: REGION_B }),
    ];
    const first = groupRoutesByRegionPair(input);
    const second = groupRoutesByRegionPair([...input].reverse());
    expect(first).toEqual(second);
    expect(first.map((pair) => `${pair.fromRegion}|${pair.toRegion}`)).toEqual([
      `${REGION_A}|${REGION_B}`,
    ]);
  });
});

describe('groupRoutesByLocationPair', () => {
  it('同一对地点只留一条线，方向按 id 排', () => {
    const grouped = groupRoutesByLocationPair([
      drawable(),
      drawable({
        route: route({ route_id: '2', kind: 'voyage', safety: 4 }),
        fromLocation: LOC_B,
        toLocation: LOC_A,
        fromRegion: REGION_B,
        toRegion: REGION_A,
      }),
    ]);
    expect(grouped).toHaveLength(1);
    expect(grouped[0]).toMatchObject({
      fromLocation: LOC_A,
      toLocation: LOC_B,
      count: 2,
      kinds: ['treaty', 'voyage'],
      bestSafety: 4,
    });
  });
});

describe('layoutRegionLocations', () => {
  it('只有一个地点时放在正中，半径为 0', () => {
    const layout = layoutRegionLocations([location()]);
    expect(layout.radius).toBe(0);
    expect(layout.nodes[0]?.x).toBe(MAP_NODE_PAD);
    expect(layout.nodes[0]?.y).toBe(MAP_NODE_PAD);
    expect(layout.width).toBe(MAP_NODE_PAD * 2);
  });

  it('多个地点按名字排序后摊在圆周上，半径不小于 130', () => {
    const layout = layoutRegionLocations([
      location({ id: LOC_B, name: 'beta' }),
      location({ id: LOC_A, name: 'alpha' }),
    ]);
    expect(layout.nodes.map((node) => node.location.name)).toEqual(['alpha', 'beta']);
    expect(layout.radius).toBe(130);
    expect(layout.width).toBe(2 * (130 + MAP_NODE_PAD));
    // 第一个节点在正上方（角度 -90°），第二个在正下方。
    expect(layout.nodes[0]?.x).toBe(layout.centerX);
    expect(layout.nodes[0]?.y).toBe(MAP_NODE_PAD);
    expect(layout.nodes[1]?.y).toBe(layout.centerY + 130);
  });

  it('地点多时半径随数量增长，不留重叠', () => {
    const many = Array.from({ length: 6 }, (_, index) =>
      location({ id: `LOCATION${'X'.repeat(18)}${index}`, name: `n${index}` }),
    );
    expect(layoutRegionLocations(many).radius).toBe(204);
  });

  it('nodeOf 找不到就 null，不吸到最近的节点', () => {
    const layout = layoutRegionLocations([location()]);
    expect(nodeOf(layout, LOC_A)).not.toBeNull();
    expect(nodeOf(layout, LOC_B)).toBeNull();
  });
});

describe('asLiteral / formatBp', () => {
  it('bigint 与 number 都转成字符串，不出现 NaN 或 [object Object]', () => {
    expect(asLiteral(1200n)).toBe('1200');
    expect(asLiteral(12)).toBe('12');
    expect(asLiteral(Number.NaN)).toBe('未测量');
    expect(asLiteral(null)).toBe('未测量');
    expect(asLiteral(undefined)).toBe('未测量');
  });

  it('基点转百分比留一位小数', () => {
    expect(formatBp(1200)).toBe('12.0%');
    expect(formatBp(0)).toBe('0.0%');
    expect(formatBp(null)).toBe('未测量');
  });
});
