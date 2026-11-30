/**
 * 地点内部（LocationInterior）的测试。
 *
 * 这一块是六层的拼接面，最容易出的错是「一层没读到」被写成「这里没有」。
 * 所以每个来源都钉两件事：读到空、读不出来，说法必须不一样。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  BeingRow,
  BuildingRow,
  EventRow,
  FieldCropRow,
  HerdBreedRow,
  LocationMaterialRow,
  LocationRow,
  MaterialEntityRow,
  MarketRow,
  MaterialView,
  RegionRow,
  RouteRow,
  StructureWorkRow,
  WorkshopRow,
} from '@worldcreation/contracts';

import { LocationInterior, buildingPhaseLabel, type LayerReadState } from './LocationInterior';
import type { DrawableRoute } from './mapDrill';
import { createStubEntityHistoryClient, type EntityHistoryClient } from '../state/history/client';

const REGION_A = 'REGIONAAAAAAAAAAAAAAAAAAAA';
const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';
const LOC_A = 'LOCATIONAAAAAAAAAAAAAAAAAA';
const LOC_B = 'LOCATIONBBBBBBBBBBBBBBBBBB';
const BEING_A = 'BEINGAAAAAAAAAAAAAAAAAAAAA';
const WORLD = '11111111111111111111111111111111';

function region(overrides: Partial<RegionRow> = {}): RegionRow {
  return {
    id: REGION_A,
    name: '河湾',
    climate_code: 3,
    food_capacity_g: 120_000n,
    x: 0,
    y: 0,
    location_count: 1,
    alive_beings: 3,
    ...overrides,
  };
}

function location(overrides: Partial<LocationRow> = {}): LocationRow {
  return {
    id: LOC_A,
    region: REGION_A,
    region_name: '河湾',
    name: '渡口',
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

function being(overrides: Partial<BeingRow> = {}): BeingRow {
  return {
    being_id: BEING_A,
    name: '阿灰',
    location_id: LOC_A,
    location_name: '渡口',
    hunger_bp: 1_000,
    energy_bp: 9_000,
    alive: true,
    ...overrides,
  } as BeingRow;
}

function market(overrides: Partial<MarketRow> = {}): MarketRow {
  return {
    location: LOC_A,
    location_name: '渡口',
    region_name: '河湾',
    tax_bp: 500,
    chartered_at: '12',
    goods: [
      {
        code: 0,
        name: 'grain',
        stock_g: 900n,
        produced_last_g: 40n,
        consumed_last_g: 30n,
        price: 7n,
      },
    ],
    ...overrides,
  };
}

function workshop(overrides: Partial<WorkshopRow> = {}): WorkshopRow {
  return {
    workshop_id: '3301',
    location: LOC_A,
    location_name: '渡口',
    founder: BEING_A,
    founder_name: '阿灰',
    scale: 'artisan',
    scale_code: 3,
    workforce: 4,
    specialty: 'pottery',
    day: 21,
    ...overrides,
  };
}

function piece(overrides: Partial<MaterialEntityRow> = {}): MaterialEntityRow {
  return {
    entity_id: 'STRUCTUREAAAAAAAAAAAAAAAAA',
    entity_kind: 'structure',
    entity_kind_name: '建筑',
    label: '谷仓',
    note: '已落成 · 完好度 100.0%',
    // 分组码（JOB-0119）：默认跟着 workRow() 的 work = 3，这样默认夹具里它属于粮仓那组。
    group_code: 3,
    ...overrides,
  };
}

function building(overrides: Partial<BuildingRow> = {}): BuildingRow {
  return {
    building_id: '9001',
    location: LOC_A,
    location_name: '渡口',
    phase: 'done',
    phase_code: 2,
    level: 2,
    day: 83,
    ...overrides,
  };
}

function materialRow(overrides: Partial<LocationMaterialRow> = {}): LocationMaterialRow {
  return {
    location: LOC_A,
    location_name: '渡口',
    region: REGION_A,
    region_name: '河湾',
    parcel_count: 4,
    parcel_area_bp: 10_000n,
    structure_count: 3,
    built_structure_count: 2,
    field_count: 2,
    field_area_bp: 4_000n,
    herd_count: 1,
    head_count: 12,
    deposit_count: 1,
    deposit_remaining_g: 5_000n,
    entities: [],
    vehicle_count: 2,
    vehicle_load_g: 400n,
    structure_groups: [workRow()],
    field_groups: [cropRow()],
    herd_groups: [breedRow()],
    ...overrides,
  };
}

function workRow(overrides: Partial<StructureWorkRow> = {}): StructureWorkRow {
  return {
    work: 3,
    code: 'granary',
    name_zh: '粮仓',
    kind: 'building',
    structure_count: 2,
    built_count: 1,
    building_count: 1,
    ...overrides,
  };
}

function cropRow(overrides: Partial<FieldCropRow> = {}): FieldCropRow {
  return {
    crop: 1,
    code: 'wheat',
    name_zh: '小麦',
    field_count: 2,
    area_bp: 4_000n,
    average_growth_bp: 6_500,
    harvests_total: 3,
    ...overrides,
  };
}

function breedRow(overrides: Partial<HerdBreedRow> = {}): HerdBreedRow {
  return {
    breed: 2,
    code: 'cattle',
    name_zh: '黄牛',
    herd_count: 1,
    head_count: 12,
    average_condition_bp: 8_000,
    ...overrides,
  };
}

function materialView(overrides: Partial<MaterialView> = {}): MaterialView {
  return {
    regions: [],
    locations: [],
    parcels: [],
    structures: [workRow()],
    fields: [cropRow()],
    herds: [breedRow()],
    deposits: [],
    vehicles: [],
    total_parcel_count: 4,
    total_parcel_area_bp: 10_000n,
    total_structure_count: 2,
    total_built_structure_count: 1,
    total_field_count: 2,
    total_field_area_bp: 4_000n,
    total_herd_count: 1,
    total_head_count: 12,
    total_deposit_count: 1,
    total_deposit_remaining_g: 5_000n,
    total_deposit_mined_g: 0n,
    total_vehicle_count: 2,
    total_vehicle_load_g: 400n,
    ...overrides,
  };
}

function event(overrides: Partial<EventRow> = {}): EventRow {
  return {
    sequence: '1',
    tick: '7',
    kind: 'being.contact',
    subject_id: BEING_A,
    place_id: null,
    place_name: null,
    summary: 'being.contact by entity:BEINGA',
    ...overrides,
  };
}

function drawable(overrides: Partial<DrawableRoute> = {}): DrawableRoute {
  const route: RouteRow = {
    route_id: '1',
    from: LOC_A,
    from_name: '渡口',
    to: LOC_B,
    to_name: '哨所',
    safety: 4,
    kind: 'voyage',
    day: 9,
    ...(overrides.route ?? {}),
  };
  return {
    route,
    fromLocation: LOC_A,
    toLocation: LOC_B,
    fromRegion: REGION_A,
    toRegion: REGION_B,
    ...overrides,
  };
}

function renderInterior(
  overrides: {
    beings?: readonly BeingRow[] | null;
    economy?: LayerReadState;
    market?: MarketRow | null;
    industry?: LayerReadState;
    workshops?: readonly WorkshopRow[] | null;
    culture?: LayerReadState;
    buildings?: readonly BuildingRow[] | null;
    material?: LayerReadState;
    materialView?: MaterialView | null;
    materialRow?: LocationMaterialRow | null;
    routes?: readonly DrawableRoute[];
    events?: readonly EventRow[] | null;
    onOpenEvents?: () => void;
    worldId?: string | null;
    historyClient?: EntityHistoryClient;
  } = {},
) {
  const onOpenEvents = overrides.onOpenEvents ?? vi.fn();
  const utils = render(
    <LocationInterior
      location={location()}
      region={region()}
      beings={overrides.beings === undefined ? [being()] : overrides.beings}
      economy={overrides.economy ?? 'ready'}
      market={overrides.market === undefined ? market() : overrides.market}
      industry={overrides.industry ?? 'ready'}
      workshops={overrides.workshops === undefined ? [workshop()] : overrides.workshops}
      culture={overrides.culture ?? 'ready'}
      buildings={overrides.buildings === undefined ? [building()] : overrides.buildings}
      material={overrides.material ?? 'ready'}
      materialView={overrides.materialView === undefined ? materialView() : overrides.materialView}
      materialRow={overrides.materialRow === undefined ? materialRow() : overrides.materialRow}
      routes={overrides.routes ?? []}
      regionNames={new Map([
        [REGION_A, '河湾'],
        [REGION_B, '北坡'],
      ])}
      locationNames={new Map([
        [LOC_A, '渡口'],
        [LOC_B, '哨所'],
      ])}
      events={overrides.events === undefined ? [event()] : overrides.events}
      onOpenEvents={onOpenEvents}
      worldId={overrides.worldId === undefined ? WORLD : overrides.worldId}
      historyClient={overrides.historyClient}
    />,
  );
  return { ...utils, onOpenEvents };
}

describe('LocationInterior / 抬头', () => {
  it('名字来自地点本身，并说明坐标归区域', () => {
    renderInterior();
    const head = screen.getByTestId('location-interior').textContent ?? '';
    expect(head).toContain('渡口');
    expect(head).toContain('河湾');
    expect(head).toContain('地点自己没有坐标');
  });
});

describe('LocationInterior / 居民', () => {
  it('列出生灵与饥饿、精力百分比', () => {
    renderInterior();
    const row = screen.getByTestId(`location-interior-being-${BEING_A}`);
    expect(row.textContent).toContain('阿灰');
    expect(row.textContent).toContain('饥饿 10.0%');
    expect(row.textContent).toContain('精力 90.0%');
  });

  it('没读到名单时说「不是这里没人」', () => {
    renderInterior({ beings: null });
    expect(screen.getByTestId('location-interior-beings-unavailable').textContent).toContain(
      '不是这里没人',
    );
    expect(screen.queryByTestId('location-interior-no-beings')).toBeNull();
  });

  it('名单读到但是空的时候才说没人', () => {
    renderInterior({ beings: [] });
    expect(screen.getByTestId('location-interior-no-beings').textContent).toContain('没有活人');
  });
});

describe('LocationInterior / 市场', () => {
  it('读到市场时给税率、特许与货架表', () => {
    renderInterior();
    expect(screen.getByTestId('location-interior-market-facts').textContent).toContain('税率 5.0%');
    expect(screen.getByTestId('location-interior-market-facts').textContent).toContain('tick 12');
    const goods = screen.getByTestId('location-interior-market-goods');
    expect(goods.textContent).toContain('grain');
    expect(goods.textContent).toContain('900');
    expect(goods.textContent).toContain('40');
  });

  it('经济层没读到时不替它说「没有市场」', () => {
    renderInterior({ economy: 'error', market: null });
    expect(screen.getByTestId('location-interior-market-unavailable').textContent).toContain(
      '经济层没读到',
    );
    expect(screen.queryByTestId('location-interior-no-market')).toBeNull();
  });

  it('读到但没有市场记录，才是「没有」', () => {
    renderInterior({ market: null });
    expect(screen.getByTestId('location-interior-no-market').textContent).toContain('没有市场记录');
  });

  it('市场在但货架空着时单独说一句', () => {
    renderInterior({ market: market({ goods: [] }) });
    expect(screen.getByTestId('location-interior-market-empty')).toBeTruthy();
  });
});

describe('LocationInterior / 作坊', () => {
  it('列出门类、规模、用工与创办人', () => {
    renderInterior();
    const row = screen.getByTestId('location-interior-workshop-3301');
    expect(row.textContent).toContain('pottery');
    expect(row.textContent).toContain('artisan');
    expect(row.textContent).toContain('用工 4');
    expect(row.textContent).toContain('阿灰');
  });

  it('工业层没读到与没有作坊分开说', () => {
    renderInterior({ industry: 'error', workshops: null });
    expect(screen.getByTestId('location-interior-workshops-unavailable')).toBeTruthy();
    renderInterior({ workshops: [] });
    expect(screen.getByTestId('location-interior-no-workshops')).toBeTruthy();
  });
});

describe('LocationInterior / 建筑（文化层）', () => {
  it('列出等级、阶段与定址日，并声明没有住户', () => {
    renderInterior();
    const row = screen.getByTestId('location-interior-building-9001');
    expect(row.textContent).toContain('2 级');
    expect(row.textContent).toContain('已建成');
    expect(row.textContent).toContain('第 83 天');
    expect(row.getAttribute('data-phase')).toBe('done');
    expect(row.getAttribute('data-level')).toBe('2');
    expect(screen.getByTestId('location-interior-buildings-caveat').textContent).toContain(
      '房子里面的',
    );
  });

  it('阶段码认不出来时照实印码，不挑一个像样的中文', () => {
    expect(buildingPhaseLabel('done', 2)).toBe('已建成');
    expect(buildingPhaseLabel('derelict', 3)).toBe('已废弃');
    expect(buildingPhaseLabel('mystery', 7)).toBe('阶段码 7');
  });

  it('文化层没读到与没有建筑分开说', () => {
    renderInterior({ culture: 'error', buildings: null });
    expect(screen.getByTestId('location-interior-buildings-unavailable')).toBeTruthy();
    renderInterior({ buildings: [] });
    expect(screen.getByTestId('location-interior-no-buildings')).toBeTruthy();
  });

  it('正在读文化层时不说「没有建筑」', () => {
    renderInterior({ culture: 'loading', buildings: null });
    expect(screen.getByTestId('location-interior-buildings').textContent).toContain('正在读文化层');
    expect(screen.queryByTestId('location-interior-buildings-unavailable')).toBeNull();
  });
});

describe('LocationInterior / 路线', () => {
  it('对端名字、门类中文、安全与天数都上屏', () => {
    renderInterior({ routes: [drawable()] });
    const row = screen.getByTestId('location-interior-route-1');
    expect(row.textContent).toContain('→ 哨所');
    expect(row.textContent).toContain('航行');
    expect(row.textContent).toContain('安全 4/5');
    expect(row.textContent).toContain('tick 9');
    expect(row.textContent).toContain('北坡');
  });

  it('没有路线时说没有，而不是留空', () => {
    renderInterior({ routes: [] });
    expect(screen.getByTestId('location-interior-no-routes')).toBeTruthy();
  });
});

describe('LocationInterior / 事件', () => {
  it('事件按 tick 与摘要列出，并给全量入口', () => {
    const { onOpenEvents } = renderInterior();
    expect(screen.getByTestId('location-interior-event-1').textContent).toContain('being.contact');
    fireEvent.click(screen.getByText('在事件分区看全部 ›'));
    expect(onOpenEvents).toHaveBeenCalledTimes(1);
  });

  it('事件读不出来与此刻没有事件分开说', () => {
    renderInterior({ events: null });
    expect(screen.getByTestId('location-interior-events-unavailable')).toBeTruthy();
    renderInterior({ events: [] });
    expect(screen.getByTestId('location-interior-no-events')).toBeTruthy();
  });
});

describe('LocationInterior / 物质层计数', () => {
  it('把这一地点的六类计数与面积份额一次说全', () => {
    renderInterior();
    const counts = screen.getByTestId('location-interior-material-counts').textContent ?? '';
    expect(counts).toContain('建筑 3 栋（已建成 2）');
    expect(counts).toContain('地块 4 块（面积份额 100.0%）');
    expect(counts).toContain('田块 2 块（面积份额 40.0%）');
    expect(counts).toContain('畜群 1 群（12 头）');
    expect(counts).toContain('矿脉 1 处（剩余 5000 克）');
    expect(counts).toContain('载具 2 辆（载重 400 克）');
  });

  it('物质层没读到时不冒充「这里没有实体」', () => {
    renderInterior({ material: 'error', materialView: null, materialRow: null });
    expect(screen.getByTestId('location-interior-material-unavailable').textContent).toContain(
      '或者这一地点上一个物质实体都没有',
    );
    expect(screen.queryByTestId('location-interior-material-counts')).toBeNull();
  });

  it('正在读物质层时只说正在读', () => {
    renderInterior({ material: 'loading', materialView: null, materialRow: null });
    expect(screen.getByTestId('location-interior-buildings').textContent).toContain('正在读物质层');
    expect(screen.queryByTestId('location-interior-material-unavailable')).toBeNull();
  });
});

describe('LocationInterior / 作品种类', () => {
  it('按作品种类列出中文名、类别、总数与建成、在建', () => {
    renderInterior();
    const row = screen.getByTestId('location-interior-work-3');
    expect(row.textContent).toContain('粮仓');
    expect(row.textContent).toContain('建筑');
    expect(row.textContent).toContain('2');
    expect(row.textContent).toContain('1');
  });

  it('目录里查不到的作品照实印 unknown id，并说类别未知', () => {
    // 地点行自带分组，作品表从本地点读，所以这里覆盖地点行而不是全世界的表。
    renderInterior({
      materialRow: materialRow({
        structure_groups: [workRow({ work: 7, code: 'unknown-7', name_zh: '', kind: '' })],
      }),
    });
    const row = screen.getByTestId('location-interior-work-7');
    expect(row.textContent).toContain('unknown-7');
    expect(row.textContent).toContain('类别未知');
  });

  it('这一地点没有建筑作品时说没有，而不是留空', () => {
    renderInterior({ materialRow: materialRow({ structure_groups: [] }) });
    expect(screen.getByTestId('location-interior-no-works').textContent).toContain(
      '还没有任何建筑作品',
    );
    expect(screen.queryByTestId('location-interior-works-table')).toBeNull();
  });

  it('物质层没读到时不列作品种类', () => {
    renderInterior({ material: 'error', materialView: null, materialRow: null });
    expect(screen.getByTestId('location-interior-works-unavailable')).toBeTruthy();
  });
});

describe('LocationInterior / 田块与畜群', () => {
  it('田块按作物列出面积份额与成熟度', () => {
    renderInterior();
    expect(screen.getByTestId('location-interior-field-counts').textContent).toContain('40.0%');
    const row = screen.getByTestId('location-interior-crop-1');
    expect(row.textContent).toContain('小麦');
    expect(row.textContent).toContain('40.0%');
    expect(row.textContent).toContain('65.0%');
    expect(row.textContent).toContain('3');
  });

  it('畜群按品种列出头数与体况', () => {
    renderInterior();
    expect(screen.getByTestId('location-interior-herd-counts').textContent).toContain('12');
    const row = screen.getByTestId('location-interior-breed-2');
    expect(row.textContent).toContain('黄牛');
    expect(row.textContent).toContain('12');
    expect(row.textContent).toContain('80.0%');
  });

  it('这一地点没有田块记录与「读不到」分开说', () => {
    renderInterior({ materialRow: null });
    expect(screen.getByTestId('location-interior-no-fields')).toBeTruthy();
    expect(screen.getByTestId('location-interior-no-herds')).toBeTruthy();
    expect(screen.queryByTestId('location-interior-fields-unavailable')).toBeNull();
  });

  it('这一地点没有作物与牲畜时各自说没有', () => {
    renderInterior({ materialRow: materialRow({ field_groups: [], herd_groups: [] }) });
    expect(screen.getByTestId('location-interior-no-crops')).toBeTruthy();
    expect(screen.getByTestId('location-interior-no-breeds')).toBeTruthy();
  });
});


describe('LocationInterior / 履历（JOB-0109）', () => {
  it('没接上履历读口时居民行上没有按钮', () => {
    renderInterior();
    expect(screen.queryByTestId(`location-interior-being-history-${BEING_A}`)).toBeNull();
  });

  it('点「看履历」在同一块里展开，再点收起', async () => {
    const client = createStubEntityHistoryClient({
      answers: {
        [BEING_A]: {
          world_id: WORLD,
          entity_id: BEING_A,
          entity_kind: 'being',
          entity_kind_name: '人',
          order: 'newest_first',
          now_tick: '40',
          limit: 100,
          returned: 1,
          truncated: false,
          coverage: 'complete',
          notes: [],
          rows: [
            {
              tick: '40',
              sequence: 1,
              kind: 'being.born',
              kind_name: '出生',
              summary: '阿灰出生了。',
              place_id: LOC_A,
              place_name: '渡口',
              source: 'live',
            },
          ],
        },
      },
    });
    renderInterior({ historyClient: client });

    // 没点之前不请求、也不出现面板。
    expect(screen.queryByTestId('entity-history')).toBeNull();

    fireEvent.click(screen.getByTestId(`location-interior-being-history-${BEING_A}`));

    const rows = await screen.findByTestId('entity-history-rows');
    expect(rows.textContent).toContain('出生');
    expect(screen.getByTestId('entity-history').textContent).toContain('阿灰 的履历');

    fireEvent.click(screen.getByTestId('entity-history-close'));
    expect(screen.queryByTestId('entity-history')).toBeNull();
  });

  it('点器物的「看履历」问的是这一件器物，而不是这个地点', async () => {
    const pieceId = 'STRUCTUREAAAAAAAAAAAAAAAAA';
    const asked: string[] = [];
    const client = createStubEntityHistoryClient({
      onRead: (entityId) => {
        asked.push(entityId);
      },
      answers: {
        [pieceId]: {
          world_id: WORLD,
          entity_id: pieceId,
          entity_kind: 'structure',
          entity_kind_name: '建筑',
          order: 'newest_first',
          now_tick: '40',
          limit: 100,
          returned: 1,
          truncated: false,
          coverage: 'partial',
          notes: ['物质层不留变更日志，所以这一段没记。'],
          rows: [
            {
              tick: '12',
              sequence: null,
              kind: 'state.structure_built',
              kind_name: '建筑落成（状态推导）',
              summary: '这件建筑在第 12 tick 落成。',
              place_id: LOC_A,
              place_name: '渡口',
              source: 'state',
            },
          ],
        },
      },
    });
    renderInterior({
      historyClient: client,
      materialRow: materialRow({ entities: [piece({ entity_id: pieceId })] }),
    });

    fireEvent.click(screen.getByTestId(`location-interior-entity-history-${pieceId}`));

    const rows = await screen.findByTestId('entity-history-rows');
    expect(rows.textContent).toContain('落成');
    // 标题带上器物名与种类，免得把「建筑的履历」看成「这个地点的履历」。
    expect(screen.getByTestId('entity-history').textContent).toContain('谷仓（建筑） 的履历');
    expect(asked).toEqual([pieceId]);
  });

  it('这一地点没有器物时说「还没有」，而不是说物质层读不出来', () => {
    renderInterior({ historyClient: createStubEntityHistoryClient() });
    expect(screen.getByTestId('location-interior-no-entities')).toBeTruthy();
    expect(screen.queryByTestId('location-interior-entities-unavailable')).toBeNull();
  });
});
/*
 * 分组行可展开个体（JOB-0119）。
 *
 * 作品种类 / 田块按作物 / 畜群按品种这三张表原来只有汇总行；现在点一下分组格，
 * 当场列出这一组的逐件个体。四件事要钉住：默认收起、只列本组、能再收起、
 * 没有个体的分组不渲染按钮。
 */
describe('物质层：分组行可展开个体（JOB-0119）', () => {
  const structurePiece = piece({ entity_id: 'STRUCTUREAAAAAAAAAAAAAAAAA', label: '谷仓' });
  const fieldPiece = piece({
    entity_id: 'FIELDAAAAAAAAAAAAAAAAAAAAA',
    entity_kind: 'field',
    entity_kind_name: '田块',
    label: '东坡田',
    note: '',
    group_code: 1,
  });
  const herdPiece = piece({
    entity_id: 'HERDAAAAAAAAAAAAAAAAAAAAAA',
    entity_kind: 'herd',
    entity_kind_name: '畜群',
    label: '北坡牛群',
    note: '体况 80.0%',
    group_code: 2,
  });
  const interior = () =>
    renderInterior({
      materialRow: materialRow({ entities: [structurePiece, fieldPiece, herdPiece] }),
    });

  it('默认收起：分组格只显示组名，不提前列出个体', () => {
    interior();
    const cell = screen.getByTestId('location-interior-work-group-3');
    expect(cell.textContent).toContain('粮仓');
    expect(screen.queryByTestId('location-interior-work-group-3-members')).toBeNull();
    expect(screen.queryByTestId('location-interior-work-group-3-member-STRUCTUREAAAAAAAAAAAAAAAAA')).toBeNull();
  });

  it('展开作品种类的一组：只列这一组的个体，田块那组不跟着开', () => {
    interior();
    fireEvent.click(screen.getByTestId('location-interior-work-group-3-toggle'));
    const members = screen.getByTestId('location-interior-work-group-3-members');
    expect(members.textContent).toContain('谷仓');
    expect(members.textContent).toContain('（已落成 · 完好度 100.0%）');
    expect(members.textContent).not.toContain('东坡田');
    expect(screen.queryByTestId('location-interior-crop-group-1-members')).toBeNull();
  });

  it('田块按作物：展开后列出这一作物的田块，note 为空时不印空括号', () => {
    interior();
    fireEvent.click(screen.getByTestId('location-interior-crop-group-1-toggle'));
    const members = screen.getByTestId('location-interior-crop-group-1-members');
    expect(members.textContent).toContain('东坡田');
    expect(members.textContent).not.toContain('谷仓');
    expect(members.textContent).not.toContain('（）');
  });

  it('畜群按品种：展开后列出这一品种的畜群', () => {
    interior();
    fireEvent.click(screen.getByTestId('location-interior-breed-group-2-toggle'));
    const members = screen.getByTestId('location-interior-breed-group-2-members');
    expect(members.textContent).toContain('北坡牛群');
    expect(members.textContent).toContain('（体况 80.0%）');
  });

  it('再点一次收起，aria-expanded 跟着状态走', () => {
    interior();
    const toggle = screen.getByTestId('location-interior-work-group-3-toggle');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(screen.queryByTestId('location-interior-work-group-3-members')).toBeNull();
  });

  it('没有个体的分组不给按钮，仍把组名写在原处', () => {
    renderInterior({
      materialRow: materialRow({
        structure_groups: [workRow({ work: 7, code: 'mill', name_zh: '磨坊' })],
        entities: [structurePiece],
      }),
    });
    const cell = screen.getByTestId('location-interior-work-group-7');
    expect(cell.textContent).toContain('磨坊');
    expect(screen.queryByTestId('location-interior-work-group-7-toggle')).toBeNull();
  });

  it('在分组里点个体仍然查这一件的履历，复用同一个履历面板', async () => {
    const asked: string[] = [];
    const client = createStubEntityHistoryClient({
      onRead: (entityId) => {
        asked.push(entityId);
      },
      answers: {
        STRUCTUREAAAAAAAAAAAAAAAAA: {
          world_id: WORLD,
          entity_id: 'STRUCTUREAAAAAAAAAAAAAAAAA',
          entity_kind: 'structure',
          entity_kind_name: '建筑',
          order: 'newest_first',
          now_tick: '40',
          limit: 100,
          returned: 1,
          truncated: false,
          coverage: 'partial',
          notes: ['物质层不留变更日志，所以这一段没记。'],
          rows: [
            {
              tick: '12',
              sequence: null,
              kind: 'state.structure_built',
              kind_name: '建筑落成（状态推导）',
              summary: '这件建筑在第 12 tick 落成。',
              place_id: LOC_A,
              place_name: '渡口',
              source: 'state',
            },
          ],
        },
      },
    });
    renderInterior({
      historyClient: client,
      materialRow: materialRow({ entities: [structurePiece] }),
    });

    fireEvent.click(screen.getByTestId('location-interior-work-group-3-toggle'));
    fireEvent.click(
      screen.getByTestId('location-interior-work-group-3-pick-STRUCTUREAAAAAAAAAAAAAAAAA'),
    );

    const rows = await screen.findByTestId('entity-history-rows');
    expect(rows.textContent).toContain('落成');
    expect(screen.getByTestId('entity-history').textContent).toContain('谷仓 的履历');
    expect(asked).toEqual(['STRUCTUREAAAAAAAAAAAAAAAAA']);
  });
});

