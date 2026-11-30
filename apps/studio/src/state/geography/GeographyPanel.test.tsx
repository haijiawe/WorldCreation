/**
 * 地理层面板的测试。
 *
 * 这些测试断言的是「玩家看到的字」，不是「组件渲染不崩」：百分比必须是算出来的
 * 具体数字，容量为 0 必须是 `—`，同一格的两个区域必须都出现，长 id 必须截断而
 * `title` 必须是完整值。
 *
 * 关于 `as unknown as`：生成物把 i64 声明成 `bigint`，但 serde 发的是 JSON number，
 * 运行时实际是 number。测试必须能把 `1234`（number）塞进 `bigint` 字段，否则
 * 「bigint 与 number 两种输入都格式化正确」这条根本测不了。所有宽松都收敛在下面
 * 三个 fixture 工厂里，用例本身仍是强类型的。
 */
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { CityRow, GeographyView, LocationRow, RegionRow } from '@worldcreation/contracts';

import { GeographyPanel } from './GeographyPanel';

/** 26 字符、base32 形状的 id；前缀不同，才看得出「前 6 位」有没有截对。 */
function idOf(tail: string): string {
  // 与真实 id 同向：高 8 位是实体种类（同表内全部相同），尾部才是区分点。
  return tail.padStart(26, 'A');
}

function region(overrides: Record<string, unknown> = {}): RegionRow {
  return {
    id: idOf('NORTH1'),
    name: '北部平原',
    climate_code: 3,
    food_capacity_g: 1000n,
    x: 0,
    y: 0,
    location_count: 2,
    alive_beings: 7,
    ...overrides,
  } as unknown as RegionRow;
}

function location(overrides: Record<string, unknown> = {}): LocationRow {
  return {
    id: idOf('LOC001'),
    region: idOf('NORTH1'),
    region_name: '北部平原',
    name: '石桥镇',
    food_stock_g: 250n,
    food_capacity_g: 1000n,
    regen_per_tick_g: 10n,
    alive_beings: 3,
    seats: 62,
    has_market: false,
    chartered_at: null,
    city: null,
    city_name: null,
    ...overrides,
  } as unknown as LocationRow;
}

function view(overrides: Record<string, unknown> = {}): GeographyView {
  return {
    regions: [],
    locations: [],
    cities: [],
    grid_columns: 0,
    grid_rows: 0,
    total_food_capacity_g: 0n,
    total_food_stock_g: 0n,
    ...overrides,
  } as unknown as GeographyView;
}

function city(overrides: Record<string, unknown> = {}): CityRow {
  return {
    id: idOf('CITY01'),
    region: idOf('NORTH1'),
    region_name: '北部平原',
    name: '北部平原城',
    founded_tick: '0',
    location_count: 2,
    alive_beings: 7,
    reference_name: '宿州',
    reference_country_code: 'CN',
    reference_latitude_micro_deg: 33_646_000,
    reference_longitude_micro_deg: 116_964_000,
    ...overrides,
  } as unknown as CityRow;
}

describe('GeographyPanel', () => {
  it('空态说「这是空，不是读不出来」，并且不出现任何故障措辞', () => {
    render(<GeographyPanel view={view()} />);

    const empty = screen.getByTestId('geography-panel-empty');
    expect(empty.textContent).toContain('这个世界还没有区域');
    // 必须与「读不出来」区分：这句是任务要求的措辞。
    expect(empty.textContent).toContain('这是空，不是读不出来');
    // 空态不是错误态：不出现失败/错误/异常/无法这类词。
    expect(empty.textContent).not.toMatch(/失败|错误|异常|无法/);

    // 空的时候不画图、不画表，只剩指标卡与空态说明。
    expect(screen.queryByTestId('geography-grid')).toBeNull();
    expect(screen.queryByTestId('geography-grid-narrow')).toBeNull();
    expect(screen.queryByTestId('geography-regions-table')).toBeNull();
    expect(screen.queryByTestId('geography-locations-table')).toBeNull();

    // 指标卡照常给 0：0 是测量到的 0，不是「未测量」。
    expect(screen.getByTestId('geography-metric-regions').textContent).toContain('0');
    expect(screen.getByTestId('geography-metric-locations').textContent).toContain('0');
  });

  it('栅格图是 grid_rows × grid_columns 个格子，空格带虚线标记，整块 aria-hidden', () => {
    render(
      <GeographyPanel
        view={view({
          regions: [region({ x: 0, y: 0 }), region({ id: idOf('SOUTH1'), name: '南部沼泽', x: 2, y: 1 })],
          grid_columns: 3,
          grid_rows: 2,
        })}
      />,
    );

    const grid = screen.getByTestId('geography-grid');
    expect(grid.getAttribute('data-columns')).toBe('3');
    expect(grid.getAttribute('data-rows')).toBe('2');
    // 无障碍决定：栅格是视觉辅助，表格才是信息载体，所以整块对读屏隐藏。
    expect(grid.getAttribute('aria-hidden')).toBe('true');

    const cells = screen.getAllByTestId(/^geography-grid-cell-/);
    expect(cells.length).toBe(6);

    // 有区域的两格…
    expect(screen.getByTestId('geography-grid-cell-0-0').getAttribute('data-has-region')).toBe('true');
    expect(screen.getByTestId('geography-grid-cell-2-1').getAttribute('data-has-region')).toBe('true');
    // …其余是空格，且 title 明说「这里没有区域」。
    const emptyCell = screen.getByTestId('geography-grid-cell-1-0');
    expect(emptyCell.getAttribute('data-has-region')).toBe('false');
    expect(emptyCell.getAttribute('title')).toContain('这里没有区域');
  });

  it('同一格里的多个区域都出现（格子里两个名字，title 里两条完整信息）', () => {
    render(
      <GeographyPanel
        view={view({
          regions: [
            region({ id: idOf('ALPHA1'), name: '东部高地', x: 1, y: 1, alive_beings: 4 }),
            region({ id: idOf('BETA22'), name: '东部河谷', x: 1, y: 1, alive_beings: 9 }),
          ],
          grid_columns: 2,
          grid_rows: 2,
        })}
      />,
    );

    const cell = screen.getByTestId('geography-grid-cell-1-1');
    expect(cell.getAttribute('data-region-count')).toBe('2');
    expect(cell.textContent).toContain('东部高地');
    expect(cell.textContent).toContain('东部河谷');
    expect(cell.textContent).toContain('4');
    expect(cell.textContent).toContain('9');

    const title = cell.getAttribute('title') ?? '';
    expect(title).toContain('东部高地');
    expect(title).toContain('东部河谷');
    expect(title).toContain('气候 3');
  });

  it('区域表列出坐标、气候编号、地点数、活人数与容量', () => {
    render(
      <GeographyPanel
        view={view({
          regions: [region({ x: 2, y: 5, climate_code: 11, location_count: 4, alive_beings: 21, food_capacity_g: 9000n })],
          grid_columns: 3,
          grid_rows: 6,
        })}
      />,
    );

    expect(screen.getByTestId('geography-region-name-0').textContent).toBe('北部平原');
    // 栅格坐标原样打印，不换算成经纬度。
    expect(screen.getByTestId('geography-region-coords-0').textContent).toBe('(2, 5)');
    // 气候只有编号，没有名字表。
    expect(screen.getByTestId('geography-region-climate-0').textContent).toBe('气候 11');
    expect(screen.getByTestId('geography-region-location-count-0').textContent).toBe('4');
    expect(screen.getByTestId('geography-region-beings-0').textContent).toBe('21');
    expect(screen.getByTestId('geography-region-capacity-0').textContent).toBe('9000');
  });

  it('城市表给出独立城市、地点数与现实参照；没有参照时明说不冒充世界坐标', () => {
    render(
      <GeographyPanel
        view={view({
          regions: [region({ location_count: 2, alive_beings: 7 })],
          cities: [
            city({ location_count: 2, alive_beings: 7 }),
            city({
              id: idOf('CITY02'),
              name: '北部高原城',
              location_count: 1,
              alive_beings: 0,
              reference_name: null,
              reference_country_code: null,
              reference_latitude_micro_deg: null,
              reference_longitude_micro_deg: null,
            }),
          ],
          locations: [
            location({ id: idOf('LOC001'), city: idOf('CITY01'), city_name: '北部平原城' }),
            location({ id: idOf('LOC002'), name: '无城村', city: null, city_name: null }),
          ],
          grid_columns: 1,
          grid_rows: 1,
        })}
      />,
    );

    // 指标卡是「城市数」，与区域/地点分开计数。
    expect(screen.getByTestId('geography-metric-cities').textContent).toContain('2');
    expect(screen.getByTestId('geography-city-name-0').textContent).toBe('北部平原城');
    expect(screen.getByTestId('geography-city-region-0').textContent).toBe('北部平原');
    expect(screen.getByTestId('geography-city-location-count-0').textContent).toBe('2');
    expect(screen.getByTestId('geography-city-beings-0').textContent).toBe('7');
    // 现实参照写国家与两位小数经纬度；它只是气候带类比，不是世界内坐标。
    expect(screen.getByTestId('geography-city-reference-0').textContent).toContain('宿州');
    expect(screen.getByTestId('geography-city-reference-0').textContent).toContain('CN');
    expect(screen.getByTestId('geography-city-reference-0').textContent).toContain('33.65');
    expect(screen.getByTestId('geography-city-reference-0').textContent).toContain('116.96');
    expect(screen.getByTestId('geography-city-reference-1').textContent).toBe('无现实参照');

    // 地点表回显所属城市；没有城市的地点是「未归属城市」，不是空串。
    expect(screen.getByTestId('geography-location-city-0').textContent).toBe('北部平原城');
    expect(screen.getByTestId('geography-location-city-1').textContent).toBe('未归属城市');
  });

  it('26 字符的 id 截成后 6 位加省略号，title 是完整值', () => {
    render(
      <GeographyPanel
        view={view({
          regions: [region({ id: idOf('NORTH1') })],
          locations: [location({ id: idOf('LOC001') })],
          grid_columns: 1,
          grid_rows: 1,
        })}
      />,
    );

    const regionId = screen.getByTestId('geography-region-id-0');
    expect(regionId.textContent).toBe('…NORTH1');
    expect(regionId.getAttribute('title')).toBe(idOf('NORTH1'));

    const locationId = screen.getByTestId('geography-location-id-0');
    expect(locationId.textContent).toBe('…LOC001');
    expect(locationId.getAttribute('title')).toBe(idOf('LOC001'));
  });

  it('has_market 为 true 与 false 的行在 data-has-market 上不同，文案也不同', () => {
    render(
      <GeographyPanel
        view={view({
          locations: [
            location({ id: idOf('MKT001'), name: '市集镇', has_market: true, chartered_at: '412' }),
            location({ id: idOf('NOM001'), name: '荒村', has_market: false }),
          ],
          total_food_capacity_g: 2000n,
          total_food_stock_g: 500n,
        })}
      />,
    );

    expect(screen.getByTestId('geography-locations-row-0').getAttribute('data-has-market')).toBe('true');
    expect(screen.getByTestId('geography-locations-row-1').getAttribute('data-has-market')).toBe('false');
    expect(screen.getByTestId('geography-location-market-0').textContent).toBe('有市场');
    expect(screen.getByTestId('geography-location-market-1').textContent).toBe('—');
    // 挂牌 tick 是十进制字符串；没有挂牌就是 —，不是 0。
    expect(screen.getByTestId('geography-location-chartered-0').textContent).toBe('412');
    expect(screen.getByTestId('geography-location-chartered-1').textContent).toBe('—');
  });

  it('容量为 0 时占比是 — 而不是 0%', () => {
    render(
      <GeographyPanel
        view={view({
          locations: [location({ food_stock_g: 0n, food_capacity_g: 0n })],
          // 总量也都是 0：卡片上的占比同样是「算不出来」。
          total_food_stock_g: 0n,
          total_food_capacity_g: 0n,
        })}
      />,
    );

    const pct = screen.getByTestId('geography-location-stock-pct-0');
    expect(pct.textContent).toBe('（—）');
    expect(screen.getByTestId('geography-location-stock-0').textContent).not.toContain('0%');

    // 指标卡的占比同理：容量 0 不是 0%。
    const totalPct = screen.getByTestId('geography-metric-food-pct');
    expect(totalPct.textContent).toBe('（—）');
    expect(totalPct.textContent).not.toContain('0%');
  });

  it('库存/容量占比算对：1234 / 5000 是 24.7%', () => {
    render(
      <GeographyPanel
        view={view({
          locations: [location({ food_stock_g: 1234n, food_capacity_g: 5000n })],
          total_food_stock_g: 1234n,
          total_food_capacity_g: 5000n,
        })}
      />,
    );

    expect(screen.getByTestId('geography-location-stock-pct-0').textContent).toBe('（24.7%）');
    expect(screen.getByTestId('geography-metric-food-pct').textContent).toBe('（24.7%）');
  });

  it('bigint 与 number 两种输入输出同一段文字', () => {
    // 先 bigint（生成物声明的类型）…
    const asBigint = render(
      <GeographyPanel
        view={view({
          locations: [location({ food_stock_g: 1234n, food_capacity_g: 5000n })],
          total_food_stock_g: 1234n,
          total_food_capacity_g: 5000n,
        })}
      />,
    );
    const bigintTotal = screen.getByTestId('geography-metric-food-value').textContent;
    const bigintStock = screen.getByTestId('geography-location-stock-0').textContent;
    asBigint.unmount();

    // …再 number（serde 实际发过来的类型）。
    render(
      <GeographyPanel
        view={view({
          locations: [location({ food_stock_g: 1234, food_capacity_g: 5000 })],
          total_food_stock_g: 1234,
          total_food_capacity_g: 5000,
        })}
      />,
    );

    expect(screen.getByTestId('geography-metric-food-value').textContent).toBe(bigintTotal);
    expect(screen.getByTestId('geography-location-stock-0').textContent).toBe(bigintStock);
    // 顺带钉住具体文字，防止两边一起变成空串也算「相同」。
    expect(bigintTotal).toBe('1234 / 5000（24.7%）');
  });

  it('区域为空但已有地点时，空态照写、地点表照画（不为了好看而藏数据）', () => {
    render(<GeographyPanel view={view({ locations: [location()], total_food_capacity_g: 1000n })} />);

    const empty = screen.getByTestId('geography-panel-empty');
    expect(empty.textContent).toContain('这个世界还没有区域');
    // 空态里必须提到还有地点，否则读者会以为整层是空的。
    expect(empty.textContent).toContain('1 个地点');
    expect(screen.getByTestId('geography-locations-table')).toBeTruthy();
    expect(screen.queryByTestId('geography-regions-table')).toBeNull();
  });

  it('有区域时不出现空态', () => {
    render(<GeographyPanel view={view({ regions: [region()], grid_columns: 1, grid_rows: 1 })} />);
    expect(screen.queryByTestId('geography-panel-empty')).toBeNull();
    expect(screen.getByTestId('geography-regions-table')).toBeTruthy();
  });
});
