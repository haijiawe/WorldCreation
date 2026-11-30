/**
 * 区级图（RegionMap）的测试。
 *
 * 这一层最容易说过头：地点在模型里没有坐标，所以这里钉的是「画出来的东西只表示
 * 连线两端有已探明路线」，以及每个节点都能用键盘走到并选中。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { LocationRow, RegionRow, RouteRow } from '@worldcreation/contracts';

import { RegionMap } from './RegionMap';
import type { DrawableRoute } from './mapDrill';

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
    location_count: 2,
    alive_beings: 7,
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
    has_market: false,
    chartered_at: null,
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
    toRegion: REGION_A,
    ...overrides,
  };
}

function renderMap(
  options: {
    locations?: readonly LocationRow[];
    routes?: readonly DrawableRoute[];
    selectedLocationId?: string | null;
    onSelectLocation?: (id: string) => void;
    onDrillLocation?: (id: string) => void;
  } = {},
) {
  const onSelectLocation = options.onSelectLocation ?? vi.fn();
  const onDrillLocation = options.onDrillLocation ?? vi.fn();
  const utils = render(
    <RegionMap
      region={region()}
      locations={
        options.locations ??
        [location(), location({ id: LOC_B, name: 'beta', has_market: true, chartered_at: '9' })]
      }
      routes={options.routes ?? []}
      regionNames={new Map([
        [REGION_A, '河湾'],
        [REGION_B, '北坡'],
      ])}
      selectedLocationId={options.selectedLocationId ?? null}
      onSelectLocation={onSelectLocation}
      onDrillLocation={onDrillLocation}
    />,
  );
  return { ...utils, onSelectLocation, onDrillLocation };
}

describe('RegionMap / 说明与空态', () => {
  it('先把「这条圈不代表距离」写在图上', () => {
    renderMap();
    const caveat = screen.getByTestId('region-map-caveat').textContent ?? '';
    expect(caveat).toContain('没有坐标');
    expect(caveat).toContain('圈');
    expect(caveat).toContain('路线');
  });

  it('没有地点时是空态，不画空画布', () => {
    renderMap({ locations: [] });
    expect(screen.getByTestId('region-map-empty')).toBeTruthy();
    expect(screen.queryByTestId('region-map-svg')).toBeNull();
  });

  it('图例说明圈里数字与市场外圈各是什么', () => {
    renderMap();
    const legend = screen.getByTestId('region-map-legend').textContent ?? '';
    expect(legend).toContain('条约路线');
    expect(legend).toContain('航行路线');
    expect(legend).toContain('活人');
    expect(legend).toContain('有市场');
    expect(legend).toContain('双击节点进入地点');
  });
});

describe('RegionMap / 节点', () => {
  it('每个地点一个节点，名字与活人数上屏', () => {
    renderMap();
    expect(screen.getByTestId(`region-map-node-${LOC_A}`)).toBeTruthy();
    expect(screen.getByTestId(`region-map-node-${LOC_B}`)).toBeTruthy();
    expect(screen.getByTestId(`region-map-name-${LOC_A}`).textContent).toBe('alpha');
    expect(screen.getByTestId(`region-map-node-${LOC_B}`).textContent).toContain('3');
  });

  it('可访问名带活人与食物库存，不只是名字', () => {
    renderMap();
    const label = screen.getByTestId(`region-map-node-${LOC_A}`).getAttribute('aria-label') ?? '';
    expect(label).toContain('alpha');
    expect(label).toContain('活人 3');
    expect(label).toContain('900/2000 克');
  });

  it('有市场的地点才画外圈', () => {
    const { container } = renderMap();
    expect(container.querySelectorAll('.region-map__market-ring')).toHaveLength(1);
    expect(screen.getByTestId(`region-map-node-${LOC_B}`).getAttribute('data-has-market')).toBe('true');
  });

  it('选中态写进 aria-pressed 与 data-selected', () => {
    renderMap({ selectedLocationId: LOC_B });
    expect(screen.getByTestId(`region-map-node-${LOC_B}`).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId(`region-map-node-${LOC_B}`).getAttribute('data-selected')).toBe('true');
    expect(screen.getByTestId(`region-map-node-${LOC_A}`).getAttribute('aria-pressed')).toBe('false');
  });

  it('点击选中；双击进入这一地点', () => {
    const { onSelectLocation, onDrillLocation } = renderMap();
    const node = screen.getByTestId(`region-map-node-${LOC_A}`);
    fireEvent.click(node);
    expect(onSelectLocation).toHaveBeenCalledWith(LOC_A);
    fireEvent.doubleClick(node);
    expect(onDrillLocation).toHaveBeenCalledWith(LOC_A);
  });

  it('键盘 Enter 与空格都选中', () => {
    const { onSelectLocation } = renderMap();
    const node = screen.getByTestId(`region-map-node-${LOC_A}`);
    fireEvent.keyDown(node, { key: 'Enter' });
    fireEvent.keyDown(node, { key: ' ' });
    expect(onSelectLocation).toHaveBeenCalledTimes(2);
  });

  it('地点没有名字时用 id 前六位，不画一个空标签', () => {
    renderMap({ locations: [location({ name: '   ' })] });
    expect(screen.getByTestId(`region-map-name-${LOC_A}`).textContent).toBe(LOC_A.slice(0, 6));
  });
});

describe('RegionMap / 路线', () => {
  it('两端都在本区的路线画成一条线，带门类与最高安全', () => {
    renderMap({ routes: [drawable()] });
    const link = screen.getByTestId(`region-map-link-${LOC_A}-${LOC_B}`);
    expect(link.getAttribute('data-kinds')).toBe('treaty');
    expect(link.getAttribute('data-best-safety')).toBe('3');
  });

  it('同一对地点有多条时只画一条，中点标条数', () => {
    const { container } = renderMap({
      routes: [drawable(), drawable({ route: route({ route_id: '2', kind: 'voyage', safety: 5 }) })],
    });
    expect(screen.getAllByTestId(`region-map-link-${LOC_A}-${LOC_B}`)).toHaveLength(1);
    expect(container.querySelector('.region-map__link-count')?.textContent).toBe('2');
    // voyage 与 treaty 混在一起时线用虚线
    expect(container.querySelector('.region-map__route--voyage')).toBeTruthy();
  });

  it('一端在本区、另一端在区外的路线不画线，只在节点上给计数与对端区名', () => {
    renderMap({
      routes: [
        drawable({ route: route({ to: LOC_C }), toLocation: LOC_C, toRegion: REGION_B }),
      ],
    });
    expect(screen.queryByTestId(`region-map-link-${LOC_A}-${LOC_C}`)).toBeNull();
    const badge = screen.getByTestId(`region-map-external-${LOC_A}`);
    expect(badge.textContent).toContain('1');
    expect(badge.textContent).toContain('北坡');
  });

  it('区外路线超过九条时写 9+', () => {
    const many = Array.from({ length: 11 }, (_, index) =>
      drawable({
        route: route({ route_id: String(index + 2), to: LOC_C }),
        toLocation: LOC_C,
        toRegion: REGION_B,
      }),
    );
    renderMap({ routes: many });
    expect(screen.getByTestId(`region-map-external-${LOC_A}`).textContent).toContain('9+');
  });
});
