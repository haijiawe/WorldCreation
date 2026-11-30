/**
 * 地图画布的测试。
 *
 * 只钉「可验证的行为」：密度分档、格子读法、选中与回调、缩放读数、图例把话说清。
 * 视口内 hover 读数依赖真实布局（jsdom 里 getBoundingClientRect 宽为 0），
 * 所以「坐标 x, y」这条读数只验初始态的「地图外」，不假装测过指针路径。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { LocationRow, RegionFlowRow, RegionRow } from '@worldcreation/contracts';

import type { RegionPairRoutes } from './mapDrill';
import { WorldMap, densityStep } from './WorldMap';

const REGION_A = 'REGIONAAAAAAAAAAAAAAAAAAAA';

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
    id: 'LOCATIONAAAAAAAAAAAAAAAAAA',
    region: REGION_A,
    region_name: '河湾',
    name: '渡口',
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

function renderMap(overrides: Partial<Parameters<typeof WorldMap>[0]> = {}) {
  const onSelectRegion = vi.fn();
  const utils = render(
    <WorldMap
      regions={[region()]}
      locations={[location()]}
      columns={2}
      rows={1}
      selectedRegionId={null}
      onSelectRegion={onSelectRegion}
      {...overrides}
    />,
  );
  return { ...utils, onSelectRegion };
}

describe('densityStep', () => {
  it.each([
    ['无人就是 0 档', 0, 10, 0],
    ['负数是 0 档（脏数据不越界）', -3, 10, 0],
    ['全场最大值是 0 时无档可分', 5, 0, 0],
    ['比值 0.2 落 1 档', 2, 10, 1],
    ['比值 0.25 落 2 档', 5, 20, 2],
    ['比值 0.5 落 3 档', 5, 10, 3],
    ['比值 0.8 落 4 档', 8, 10, 4],
    ['比值 1 落 4 档', 10, 10, 4],
  ])('%s', (_label, alive, max, expected) => {
    expect(densityStep(alive, max)).toBe(expected);
  });
});

describe('WorldMap / 格子', () => {
  it('把名字、栅格坐标与「活人 · 地点」画在格子里', () => {
    renderMap();

    expect(screen.getByTestId(`world-map-region-name-${REGION_A}`).textContent).toBe('河湾');
    const group = screen.getByTestId(`world-map-region-${REGION_A}`);
    expect(group.getAttribute('data-x')).toBe('0');
    expect(group.getAttribute('data-y')).toBe('0');
    expect(group.textContent).toContain('活人 4 · 地点 1');
  });

  it('aria-label 把坐标、活人、地点说全，读屏不必看图', () => {
    renderMap();
    const label = screen.getByTestId(`world-map-region-${REGION_A}`).getAttribute('aria-label');
    expect(label).toContain('区域 河湾');
    expect(label).toContain('坐标 0, 0');
    expect(label).toContain('活人 4');
    expect(label).toContain('地点 1');
  });

  it('名字过长时截断到 12 字以内并补省略号', () => {
    renderMap({ regions: [region({ name: '一个非常非常长的区域名字超出格子' })] });
    expect(screen.getByTestId(`world-map-region-name-${REGION_A}`).textContent).toBe(
      '一个非常非常长的区域名…',
    );
  });

  it('密度按活人相对全场最大值分档，只标在 data-density 上', () => {
    renderMap({
      regions: [
        region({ id: 'A', x: 0, alive_beings: 10 }),
        region({ id: 'B', x: 1, alive_beings: 2 }),
        region({ id: 'C', x: 2, alive_beings: 0 }),
      ],
      locations: [],
      columns: 3,
    });
    const step = (id: string) =>
      screen.getByTestId(`world-map-region-${id}`).getAttribute('data-density');
    expect(step('A')).toBe('4');
    expect(step('B')).toBe('1');
    expect(step('C')).toBe('0');
  });

  it('地点画成圆点，有市场的换成另一种；超过 9 个只写 +N', () => {
    const many = Array.from({ length: 11 }, (_, index) =>
      location({ id: `LOC-${index}`, has_market: index === 0 }),
    );
    renderMap({ locations: many });

    expect(screen.getByTestId('world-map-spot-LOC-0').getAttribute('data-has-market')).toBe('true');
    expect(screen.getByTestId('world-map-spot-LOC-1').getAttribute('data-has-market')).toBe('false');
    // 只铺 9 个，剩下 2 个写 +2
    expect(screen.getByTestId('world-map-spot-LOC-8')).toBeTruthy();
    expect(screen.queryByTestId('world-map-spot-LOC-9')).toBeNull();
    expect(screen.getByTestId(`world-map-spots-${REGION_A}`).textContent).toContain('+2');
  });

  it('空地也画出来（虚线）：那不是缺数据，是确实没有区域', () => {
    const { container } = renderMap({ columns: 2, rows: 1 });
    expect(container.querySelectorAll('rect.map__empty')).toHaveLength(2);
    // 有区域的那一格压淡，避免与实心格子打架
    expect(container.querySelectorAll('rect.map__empty--faded')).toHaveLength(1);
  });
});

describe('WorldMap / 选中', () => {
  it('点格子把区域 id 交回去；未选中时 aria-pressed 为 false', () => {
    const { onSelectRegion } = renderMap();
    const group = screen.getByTestId(`world-map-region-${REGION_A}`);
    expect(group.getAttribute('aria-pressed')).toBe('false');

    fireEvent.click(group);
    expect(onSelectRegion).toHaveBeenCalledWith(REGION_A);
  });

  it('选中态写在 aria-pressed 与 data-selected 上，并给一句提示', () => {
    renderMap({ selectedRegionId: REGION_A });
    const group = screen.getByTestId(`world-map-region-${REGION_A}`);
    expect(group.getAttribute('aria-pressed')).toBe('true');
    expect(group.getAttribute('data-selected')).toBe('true');
    expect(screen.getByTestId('world-map-selected-hint').textContent).toContain('坐标 0, 0');
  });

  it('Enter 与空格都能选中（键盘不必先点一下）', () => {
    const { onSelectRegion } = renderMap();
    const group = screen.getByTestId(`world-map-region-${REGION_A}`);

    fireEvent.keyDown(group, { key: 'Enter' });
    expect(onSelectRegion).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(group, { key: ' ' });
    expect(onSelectRegion).toHaveBeenCalledTimes(2);
  });
});

describe('WorldMap / 窗口', () => {
  it('缩放读数从 ×1.00 起，放大缩小各按一档走，复位回到 ×1.00', () => {
    renderMap();
    expect(screen.getByTestId('world-map-zoom').textContent).toBe('×1.00');

    fireEvent.click(screen.getByTestId('world-map-zoom-in'));
    expect(screen.getByTestId('world-map-zoom').textContent).toBe('×1.25');

    fireEvent.click(screen.getByTestId('world-map-zoom-out'));
    expect(screen.getByTestId('world-map-zoom').textContent).toBe('×1.00');

    fireEvent.click(screen.getByTestId('world-map-zoom-in'));
    fireEvent.click(screen.getByTestId('world-map-reset'));
    expect(screen.getByTestId('world-map-zoom').textContent).toBe('×1.00');
  });

  it('光标不在图上时读数写「地图外」，不吸到最近一格', () => {
    renderMap();
    expect(screen.getByTestId('world-map-readout').textContent).toBe('地图外');
  });

  it('事件徽章只在有归属事件时出现，超过 9 条写 9+', () => {
    const { unmount } = renderMap();
    expect(screen.queryByTestId(`world-map-activity-${REGION_A}`)).toBeNull();
    unmount();

    renderMap({ activityByRegion: new Map([[REGION_A, 12]]) });
    expect(screen.getByTestId(`world-map-activity-${REGION_A}`).textContent).toBe('9+');
  });

  it('图例把颜色说清：深浅只表示相对密度，气候编号不参与着色', () => {
    renderMap();
    const legend = screen.getByTestId('world-map-legend');
    expect(legend.textContent).toContain('活人少');
    expect(legend.textContent).toContain('活人多');
    expect(legend.textContent).toContain('归属事件条数');
    expect(legend.textContent).toContain('深浅只表示活人相对密度');
    expect(legend.textContent).toContain('气候是编号');
  });
});

describe('WorldMap / 路线叠线', () => {
  const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';

  const pair = (overrides: Partial<RegionPairRoutes> = {}): RegionPairRoutes => ({
    fromRegion: REGION_A,
    toRegion: REGION_B,
    count: 1,
    kinds: ['treaty'],
    bestSafety: 4,
    ...overrides,
  });

  function renderWithRoutes(pairs: readonly RegionPairRoutes[]) {
    return renderMap({
      regions: [region(), region({ id: REGION_B, name: '北坡', x: 1, y: 0 })],
      columns: 2,
      routePairs: pairs,
    });
  }

  it('两端都是本页区域时画一条线，带条数与最高安全', () => {
    renderWithRoutes([pair({ count: 3, bestSafety: 5 })]);
    const line = screen.getByTestId(`world-map-route-${REGION_A}-${REGION_B}`);
    expect(line.getAttribute('data-count')).toBe('3');
    expect(line.getAttribute('data-best-safety')).toBe('5');
    expect(line.querySelector('.map__route-count')?.textContent).toBe('3');
  });

  it('全部是航行时线用虚线，混了条约就是实线', () => {
    const first = renderWithRoutes([pair({ kinds: ['voyage'] })]);
    expect(document.querySelector('.map__route-line--voyage')).toBeTruthy();
    first.unmount();

    renderWithRoutes([pair({ kinds: ['treaty', 'voyage'] })]);
    expect(document.querySelector('.map__route-line--voyage')).toBeNull();
  });

  it('线画在区域之后：区域格子是不透明底，画在它下面等于看不见', () => {
    renderWithRoutes([pair()]);
    const routes = screen.getByTestId('world-map-routes');
    const lastRegion = screen.getByTestId(`world-map-region-${REGION_B}`);
    expect(lastRegion.compareDocumentPosition(routes) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('两端有一端不在本页时不画线，也不假装有', () => {
    renderWithRoutes([pair({ toRegion: 'REGION_NOT_ON_PAGE' })]);
    expect(screen.queryByTestId('world-map-routes')).toBeNull();
  });
});

describe('WorldMap / 流动叠线', () => {
  const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';

  function renderWithFlows(flows: readonly RegionFlowRow[]) {
    return renderMap({
      regions: [region(), region({ id: REGION_B, name: '北坡', x: 1, y: 0 })],
      columns: 2,
      flowPairs: flows,
    });
  }

  function pair(): RegionPairRoutes {
    return {
      fromRegion: REGION_A,
      toRegion: REGION_B,
      count: 1,
      kinds: ['treaty'],
      bestSafety: 3,
    };
  }

  function flow(overrides: Partial<RegionFlowRow> = {}): RegionFlowRow {
    return {
      from_region: REGION_A,
      to_region: REGION_B,
      count: 2,
      ...overrides,
    };
  }

  it('有流动时画一条带箭头的虚线，并把人数写在角标里', () => {
    renderWithFlows([flow({ count: 7 })]);
    const group = screen.getByTestId(`world-map-flow-${REGION_A}-${REGION_B}`);
    expect(group.getAttribute('data-count')).toBe('7');
    expect(group.querySelector('.map__flow-line')).toBeTruthy();
    expect(group.querySelector('.map__flow-arrow')).toBeTruthy();
    expect(group.querySelector('.map__flow-count')?.textContent).toBe('7');
    expect(screen.getByTestId('world-map-legend-flows')).toBeTruthy();
  });

  it('人只有一个时不画角标：那圈数字没有信息', () => {
    renderWithFlows([flow({ count: 1 })]);
    const group = screen.getByTestId(`world-map-flow-${REGION_A}-${REGION_B}`);
    expect(group.querySelector('.map__flow-count')).toBeNull();
  });

  it('流动线画在路线之后：它是更新的一层，压在上面才对', () => {
    const view = renderMap({
      regions: [region(), region({ id: REGION_B, name: '北坡', x: 1, y: 0 })],
      columns: 2,
      routePairs: [pair()],
      flowPairs: [flow()],
    });
    const flows = screen.getByTestId('world-map-flows');
    const routes = screen.getByTestId('world-map-routes');
    expect(routes.compareDocumentPosition(flows) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    view.unmount();
  });

  it('零人与端点不在本页的流动都不画', () => {
    const zero = renderWithFlows([flow({ count: 0 })]);
    expect(screen.queryByTestId('world-map-flows')).toBeNull();
    zero.unmount();

    renderWithFlows([flow({ to_region: 'REGION_NOT_ON_PAGE' })]);
    expect(screen.queryByTestId('world-map-flows')).toBeNull();
  });
});
