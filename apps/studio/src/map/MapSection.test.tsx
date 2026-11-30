/**
 * 「地图」分区的测试。
 *
 * 三件必须钉住的事：
 * 1. 只有这一分区**可见**时才读地理层（页签常挂载，后台不该空跑 IPC）；
 * 2. 事件归属按 subject 当前所在地推算，算不出来的进「未定位」而不是猜一个区；
 * 3. 空、读不出来、没有世界是三件不同的事，界面上的说法也不同。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type {
  BeingRow,
  BuildingRow,
  EventRow,
  GeographyView,
  LocationRow,
  MaterialView,
  RegionMaterialRow,
  RegionRow,
  RouteRow,
  WorldSummary,
} from '@worldcreation/contracts';

import type { EventPlaceFilter } from '../pages/world/eventPlace';
import type { PanelState } from '../pages/useProjectionPanel';
import type { StateViewClient } from '../state/client';
import type { LayerViewClient } from '../views/client';
import { MapSection, attributeEvents, gridSize, useGeographyView } from './MapSection';

const REGION_A = 'REGIONAAAAAAAAAAAAAAAAAAAA';
const REGION_B = 'REGIONBBBBBBBBBBBBBBBBBBBB';
const LOC_A = 'LOCATIONAAAAAAAAAAAAAAAAAA';
const LOC_B = 'LOCATIONBBBBBBBBBBBBBBBBBB';
const BEING_A = 'BEINGAAAAAAAAAAAAAAAAAAAAA';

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

function event(overrides: Partial<EventRow> = {}): EventRow {
  return {
    sequence: '1',
    tick: '7',
    kind: 'being.contact',
    subject_id: BEING_A,
    // 事件自带地点（JOB-0087）：默认落在 LOC_A，归属只看这一栏。
    place_id: LOC_A,
    place_name: '渡口',
    summary: 'being.contact by entity:BEINGA',
    ...overrides,
  };
}

function geography(overrides: Partial<GeographyView> = {}): GeographyView {
  return {
    regions: [region(), region({ id: REGION_B, name: '北坡', x: 1, y: 0, location_count: 0, alive_beings: 0 })],
    locations: [location(), location({ id: LOC_B, region: REGION_B, region_name: '北坡', name: '哨所', has_market: false, chartered_at: null })],
    cities: [],
    grid_columns: 2,
    grid_rows: 1,
    total_food_capacity_g: 240_000n,
    total_food_stock_g: 1_800n,
    flows: [],
    ...overrides,
  } as GeographyView;
}

function readyRows<T>(rows: readonly T[]): PanelState<T> {
  return {
    status: 'ready',
    rows,
    revision: '1',
    nextCursor: null,
    isLoadingMore: false,
    wasReset: false,
  };
}

function regionMaterial(overrides: Partial<RegionMaterialRow> = {}): RegionMaterialRow {
  return {
    region: REGION_A,
    region_name: '河湾',
    location_count: 1,
    parcel_count: 3,
    parcel_area_bp: 10_000n,
    structure_count: 2,
    built_structure_count: 1,
    field_count: 1,
    field_area_bp: 4_000n,
    herd_count: 1,
    head_count: 5,
    deposit_count: 1,
    deposit_remaining_g: 900n,
    vehicle_count: 1,
    vehicle_load_g: 30n,
    ...overrides,
  };
}

function materialView(overrides: Partial<MaterialView> = {}): MaterialView {
  return {
    regions: [],
    locations: [],
    parcels: [],
    structures: [],
    fields: [],
    herds: [],
    deposits: [],
    vehicles: [],
    total_parcel_count: 0,
    total_parcel_area_bp: 0n,
    total_structure_count: 0,
    total_built_structure_count: 0,
    total_field_count: 0,
    total_field_area_bp: 0n,
    total_herd_count: 0,
    total_head_count: 0,
    total_deposit_count: 0,
    total_deposit_remaining_g: 0n,
    total_deposit_mined_g: 0n,
    total_vehicle_count: 0,
    total_vehicle_load_g: 0n,
    ...overrides,
  };
}

function makeClient(
  view: () => Promise<GeographyView>,
  material: () => Promise<MaterialView> = async () => materialView(),
) {
  // 一个假客户端顶五层：物质层单独给 fixture，不让它去借地理层的形状。
  const spy = vi.fn(async (layer: 'material' | 'geography') => ({
    layer,
    worldId: 'WORLD0000000000000000000',
    tick: '7',
    view: layer === 'material' ? await material() : await view(),
  }));
  return { client: { view: spy } as unknown as StateViewClient, spy };
}

function renderSection(
  options: {
    view?: () => Promise<GeographyView>;
    material?: () => Promise<MaterialView>;
    beings?: PanelState<BeingRow>;
    events?: PanelState<EventRow>;
    active?: boolean;
    worldId?: string | null;
    onOpenEvents?: (filter?: EventPlaceFilter) => void;
    worlds?: readonly WorldSummary[];
    onSelectWorld?: (worldId: string) => void;
  } = {},
) {
  const { client, spy } = makeClient(
    options.view ?? (async () => geography()),
    options.material ?? (async () => materialView()),
  );
  const onOpenEvents = options.onOpenEvents ?? vi.fn();
  const utils = render(
    <MapSection
      client={client}
      worldId={options.worldId === undefined ? 'WORLD0000000000000000000' : options.worldId}
      beings={options.beings ?? readyRows([being()])}
      events={options.events ?? readyRows([event()])}
      worlds={options.worlds}
      onSelectWorld={options.onSelectWorld}
      active={options.active ?? true}
      onOpenEvents={onOpenEvents}
    />,
  );
  return { ...utils, spy, onOpenEvents };
}

describe('attributeEvents', () => {
  const regions = [region(), region({ id: REGION_B, x: 1 })];
  const locations = [location(), location({ id: LOC_B, region: REGION_B })];

  it('地点是地点：归到那个地点所在的区', () => {
    const result = attributeEvents([event({ place_id: LOC_B })], regions, locations);
    expect(result.byRegion.get(REGION_B)?.length).toBe(1);
    expect(result.unplaced).toBe(0);
    expect(result.placeless).toBe(0);
  });

  it('地点是区域本身：事件只能定位到区域一级，也归到那个区', () => {
    const result = attributeEvents([event({ place_id: REGION_B })], regions, locations);
    expect(result.byRegion.get(REGION_B)?.length).toBe(1);
    expect(result.unplaced).toBe(0);
  });

  it('没有地点的事件算「与地点无关」，不算归属失败', () => {
    const result = attributeEvents([event({ place_id: null })], regions, locations);
    expect(result.byRegion.size).toBe(0);
    expect(result.placeless).toBe(1);
    expect(result.unplaced).toBe(0);
  });

  it('地点不在这页地理里：计入未定位，不猜最近的一区', () => {
    const result = attributeEvents(
      [event({ place_id: 'LOCATIONXXXXXXXXXXXXXXXXXXX' })],
      regions,
      locations,
    );
    expect(result.byRegion.size).toBe(0);
    expect(result.unplaced).toBe(1);
  });

  it('区域不在这一页 region 清单里时，宁可未定位也不挂在图外', () => {
    const result = attributeEvents([event({ place_id: LOC_A })], [], locations);
    expect(result.byRegion.size).toBe(0);
    expect(result.unplaced).toBe(1);
  });

  it('subject 是谁不影响归属：人走了，事件仍记在当时的渡口', () => {
    const result = attributeEvents(
      [event({ place_id: LOC_A, subject_id: BEING_A })],
      regions,
      [location({ id: LOC_A, region: REGION_A })],
    );
    expect(result.byRegion.get(REGION_A)?.length).toBe(1);
  });
});

describe('gridSize', () => {
  it('声明值与实际坐标取大者，脏坐标不把区域藏到图外', () => {
    expect(gridSize([region({ x: 4 })], 2, 1)).toEqual({ columns: 5, rows: 1 });
    expect(gridSize([], 0, 0)).toEqual({ columns: 0, rows: 0 });
  });
});

describe('useGeographyView / 何时才读', () => {
  // client 必须在多次渲染之间保持同一个引用：effect 依赖它，每渲染新建一个就是无限循环
  // （这条用例最初就是这么把自己跑成 OOM 的，留着注释免得下次再踩）。
  const probeClient = {
    view: vi.fn(async () => ({ layer: 'geography' as const, worldId: 'W', tick: '1', view: geography() })),
  } as unknown as StateViewClient;

  function Probe({ enabled }: { readonly enabled: boolean }) {
    const { phase } = useGeographyView(probeClient, 'WORLD0000000000000000000', enabled);
    return <p data-testid="probe-phase">{phase.status}</p>;
  }

  it('没有世界就不发请求', async () => {
    const { spy } = renderSection({ worldId: null });
    await waitFor(() => {
      expect(screen.getByTestId('map-loading')).toBeTruthy();
    });
    expect(spy).not.toHaveBeenCalled();
  });

  it('分区不可见时不发请求，状态停在 loading', async () => {
    const { spy } = renderSection({ active: false });
    expect(screen.getByTestId('map-loading')).toBeTruthy();
    expect(spy).not.toHaveBeenCalled();
    expect(screen.queryByTestId('world-map')).toBeNull();
  });

  it('enabled 变 true 之后才读一份当前快照', async () => {
    const { rerender } = render(<Probe enabled={false} />);
    expect(screen.getByTestId('probe-phase').textContent).toBe('loading');
    rerender(<Probe enabled />);
    await waitFor(() => {
      expect(screen.getByTestId('probe-phase').textContent).toBe('ready');
    });
  });
});

describe('MapSection / 读取', () => {
  it('读成功就画地图，并把 tick 写进说明', async () => {
    renderSection();
    await screen.findByTestId('world-map');

    expect(screen.getByTestId('map-panel').textContent).toContain('tick 7');
    expect(screen.getByTestId(`world-map-region-${REGION_A}`)).toBeTruthy();
  });

  it('读失败给错误卡与重试，重试会再读一次', async () => {
    let attempt = 0;
    const { spy } = renderSection({
      view: async () => {
        attempt += 1;
        if (attempt === 1) {
          throw new Error('宿主没有响应');
        }
        return geography();
      },
    });

    const card = await screen.findByTestId('map-error');
    expect(card.textContent).toContain('重新读取地图');

    fireEvent.click(screen.getByText('重新读取地图'));
    await screen.findByTestId('world-map');
    // 物质层也会各读一次，所以只数地理层那两次：首次失败、重试成功。
    const geographyReads = spy.mock.calls.filter(([layer]) => layer === 'geography');
    expect(geographyReads).toHaveLength(2);
  });

  it('没有区域是「空」而不是「读不出来」', async () => {
    renderSection({
      view: async () => geography({ regions: [], locations: [], grid_columns: 0, grid_rows: 0 }),
    });
    const empty = await screen.findByTestId('map-empty-state');
    expect(empty.textContent).toContain('这个世界还没有区域');
    expect(screen.queryByTestId('world-map')).toBeNull();
  });
});

describe('MapSection / 选中与详情', () => {
  it('未选中时右侧说明怎么选，不装出一副「没有数据」的样子', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    expect(screen.getByTestId('map-detail-empty').textContent).toContain('还没选区域');
  });

  it('点一格之后详情给出坐标、名称、id、四项读数与地点清单', async () => {
    renderSection();
    await screen.findByTestId('world-map');

    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));

    expect(screen.getByTestId('map-detail-coords').textContent).toBe('坐标 0, 0');
    expect(screen.getByTestId('map-detail-name').textContent).toBe('河湾');
    expect(screen.getByTestId('map-detail-id').textContent).toBe(REGION_A);
    const facts = screen.getByTestId('map-detail-facts');
    expect(facts.textContent).toContain('气候编号');
    expect(facts.textContent).toContain('3');
    expect(facts.textContent).toContain('120000 克');

    const locations = screen.getByTestId('map-detail-locations');
    expect(locations.textContent).toContain('渡口');
    expect(locations.textContent).toContain('有市场（挂牌于 tick 12）');
  });

  it('再点同一格取消选中', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    const cell = screen.getByTestId(`world-map-region-${REGION_A}`);

    fireEvent.click(cell);
    expect(screen.queryByTestId('map-detail-empty')).toBeNull();
    fireEvent.click(cell);
    expect(screen.getByTestId('map-detail-empty')).toBeTruthy();
  });

  it('归属事件按事件自带的地点列出来，并写明地点不是事后猜的、只含本页', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));

    expect(screen.getByTestId('map-detail-event-count').textContent).toBe('1');
    expect(screen.getByTestId('map-detail-events').textContent).toContain('being.contact');
    const caveat = screen.getByTestId('map-detail-caveat').textContent ?? '';
    // 这三条钉的是「界面说清了归属依据」，不是措辞本身：
    // 地点是写入时记的、不是按事后位置猜的、计数只含已加载的这一页。
    expect(caveat).toContain('写入时');
    expect(caveat).toContain('不是按事后');
    expect(caveat).toContain('已加载的这一页');
  });

  it('两种「不在图上」分别计数：与地点无关的事件不算归属失败', async () => {
    renderSection({
      events: {
        status: 'ready',
        rows: [
          event({ sequence: '1', place_id: LOC_A }),
          event({ sequence: '2', place_id: null, place_name: null }),
          event({ sequence: '3', place_id: 'LOCATIONXXXXXXXXXXXXXXXXXXX', place_name: null }),
        ],
      } as unknown as PanelState<EventRow>,
    });
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));

    const caveat = screen.getByTestId('map-detail-caveat').textContent ?? '';
    expect(caveat).toContain('本页另有 1 条事件与地点无关');
    expect(caveat).toContain('另有 1 条记录的地点不在这页地理里');
    // 两者都不进这一区的事件列表。
    expect(screen.getByTestId('map-detail-event-count').textContent).toBe('1');
  });

  it('地图上的徽章与详情里的计数同源', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    expect(screen.getByTestId(`world-map-activity-${REGION_A}`).textContent).toBe('1');
  });

  it('事件投影读不出来时说「读不出来」，不说「没有事件」', async () => {
    renderSection({
      events: { status: 'error', failure: { code: 'EventFeedUnavailable', reason: null } } as unknown as PanelState<EventRow>,
    });
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));

    expect(screen.getByTestId('map-detail-events-unavailable').textContent).toContain('读不出来');
    expect(screen.queryByTestId('map-detail-no-events')).toBeNull();
    expect(screen.getByTestId('map-detail-event-count').textContent).toBe('—');
  });

  it('「在事件分区看全部」把读者送去事件分区', async () => {
    const { onOpenEvents } = renderSection();
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));
    fireEvent.click(screen.getByTestId('map-detail-open-events'));
    expect(onOpenEvents).toHaveBeenCalledTimes(1);
  });
});

describe('MapSection / 下钻（世界 → 区域 → 地点）', () => {
  /*
   * 这一组用例需要分层视图客户端：区级图要探索层的路线，地点级要经济 / 工业 /
   * 文化三层。客户端按 layer 分派，并记录读过哪些层——「只在地点级读」这条
   * 不变量只能靠调用记录来钉。
   */
  const ROUTE_AB: RouteRow = {
    route_id: '1',
    from: LOC_A,
    from_name: '渡口',
    to: LOC_B,
    to_name: '哨所',
    safety: 4,
    kind: 'voyage',
    day: 9,
  };

  const BUILDING_HERE: BuildingRow = {
    building_id: '9001',
    location: LOC_A,
    location_name: '渡口',
    phase: 'done',
    phase_code: 2,
    level: 2,
    day: 83,
  };

  const BUILDING_ELSEWHERE: BuildingRow = {
    building_id: '9002',
    location: LOC_B,
    location_name: '哨所',
    phase: 'planned',
    phase_code: 0,
    level: 1,
    day: 84,
  };

  function layered(geo: GeographyView = geography()) {
    const read: string[] = [];
    const layerView = vi.fn(async ({ layer }: { layer: string }) => {
      read.push(`layer:${layer}`);
      const view =
        layer === 'exploration'
          ? { routes: [ROUTE_AB] }
          : layer === 'industry'
            ? { workshops: [] }
            : layer === 'culture'
              ? { buildings: [BUILDING_HERE, BUILDING_ELSEWHERE] }
              : {};
      return { layer, worldId: 'WORLD0000000000000000000', tick: '7', view };
    });
    const view = vi.fn(async (layer: string) => {
      read.push(`state:${layer}`);
      return {
        layer,
        worldId: 'WORLD0000000000000000000',
        tick: '7',
        view: layer === 'economy' ? { markets: [] } : geo,
      };
    });
    return {
      read,
      client: { view } as unknown as StateViewClient,
      layerClient: { layerView } as unknown as LayerViewClient,
    };
  }

  function renderDrill(geo: GeographyView = geography()) {
    const { read, client, layerClient } = layered(geo);
    const utils = render(
      <MapSection
        client={client}
        layerClient={layerClient}
        worldId="WORLD0000000000000000000"
        beings={readyRows([being()])}
        events={readyRows([event()])}
        active
        onOpenEvents={vi.fn()}
      />,
    );
    return { ...utils, read };
  }

  async function enterRegionA() {
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));
    fireEvent.click(screen.getByTestId('map-detail-enter-region'));
    await screen.findByTestId('region-map');
  }

  it('世界级就把区与区之间的路线画出来，并标条数', async () => {
    renderDrill();
    await screen.findByTestId('world-map');
    const line = await screen.findByTestId(`world-map-route-${REGION_A}-${REGION_B}`);
    expect(line.getAttribute('data-count')).toBe('1');
  });

  it('地理层给的流动直接画到世界地图上，人数来自后端窗口', async () => {
    renderDrill(
      geography({
        flows: [{ from_region: REGION_A, to_region: REGION_B, count: 4 }],
      }),
    );
    await screen.findByTestId('world-map');
    const flow = await screen.findByTestId(`world-map-flow-${REGION_A}-${REGION_B}`);
    expect(flow.getAttribute('data-count')).toBe('4');
  });

  it('进入区级之后画地点图，面包屑把区域标成「你现在在这」', async () => {
    renderDrill();
    await enterRegionA();
    expect(screen.getByTestId('map-crumb-region').getAttribute('aria-current')).toBe('page');
    expect(screen.getByTestId('map-crumb-world').tagName).toBe('BUTTON');
    // 一端在区外的路线只在节点上计数，不画到画布边缘
    expect(screen.getByTestId(`region-map-external-${LOC_A}`)).toBeTruthy();
  });

  it('点地点节点上的「进入这一地点」下到第三级，面包屑三段', async () => {
    renderDrill();
    await enterRegionA();
    fireEvent.click(screen.getByTestId(`region-map-node-${LOC_A}`));
    fireEvent.click(screen.getByTestId('region-aside-enter'));
    await screen.findByTestId('location-interior');

    expect(screen.getByTestId('map-crumb-location').getAttribute('aria-current')).toBe('page');
    expect(screen.getByTestId('map-crumb-location').textContent).toBe('渡口');
    expect(screen.getByTestId('map-crumb-region').textContent).toBe('河湾');
  });

  it('面包屑的世界那一段能把人送回去', async () => {
    renderDrill();
    await enterRegionA();
    fireEvent.click(screen.getByTestId(`region-map-node-${LOC_A}`));
    fireEvent.click(screen.getByTestId('region-aside-enter'));
    await screen.findByTestId('location-interior');

    fireEvent.click(screen.getByTestId('map-crumb-world'));
    await screen.findByTestId('world-map');
    expect(screen.queryByTestId('location-interior')).toBeNull();
  });

  it('经济、工业、文化三层只在地点级读：世界级与区级不空跑 IPC', async () => {
    const { read } = renderDrill();
    await screen.findByTestId('world-map');
    expect(read).toContain('layer:exploration');
    expect(read).not.toContain('state:economy');
    expect(read).not.toContain('layer:industry');
    expect(read).not.toContain('layer:culture');

    await enterRegionA();
    expect(read).not.toContain('state:economy');

    fireEvent.click(screen.getByTestId(`region-map-node-${LOC_A}`));
    fireEvent.click(screen.getByTestId('region-aside-enter'));
    await screen.findByTestId('location-interior');

    await waitFor(() => {
      expect(read).toContain('state:economy');
      expect(read).toContain('layer:industry');
      expect(read).toContain('layer:culture');
    });
  });

  it('地点内部只列立在这一地点的建筑，别处的不混进来', async () => {
    renderDrill();
    await enterRegionA();
    fireEvent.click(screen.getByTestId(`region-map-node-${LOC_A}`));
    fireEvent.click(screen.getByTestId('region-aside-enter'));
    await screen.findByTestId('location-interior');

    expect(await screen.findByTestId('location-interior-building-9001')).toBeTruthy();
    expect(screen.queryByTestId('location-interior-building-9002')).toBeNull();
  });
});

describe('MapSection / 星球与时间窗（JOB-0088）', () => {
  const WORLDS: readonly WorldSummary[] = [
    { world_id: 'WORLD0000000000000000000', name: '河谷世界', tick: '120', revision: '3' },
    { world_id: 'WORLD1111111111111111111', name: '北境世界', tick: '88', revision: '1' },
  ];

  it('星球行把每个世界摆成一颗按钮，当前那颗 aria-pressed', async () => {
    renderSection({ worlds: WORLDS, onSelectWorld: vi.fn() });
    await screen.findByTestId('world-map');

    const current = screen.getByTestId('map-planet-WORLD0000000000000000000');
    const other = screen.getByTestId('map-planet-WORLD1111111111111111111');
    expect(current.getAttribute('aria-pressed')).toBe('true');
    expect(other.getAttribute('aria-pressed')).toBe('false');
    expect(other.textContent).toContain('北境世界');
    expect(other.textContent).toContain('tick 88');
  });

  it('点另一颗星球才换世界，点当前这颗不会重读', async () => {
    const onSelectWorld = vi.fn();
    renderSection({ worlds: WORLDS, onSelectWorld });
    await screen.findByTestId('world-map');

    fireEvent.click(screen.getByTestId('map-planet-WORLD0000000000000000000'));
    expect(onSelectWorld).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('map-planet-WORLD1111111111111111111'));
    expect(onSelectWorld).toHaveBeenCalledWith('WORLD1111111111111111111');
  });

  it('没有世界清单时不画星球行（测试与故事不需要它）', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    expect(screen.queryByTestId('map-planets')).toBeNull();
  });

  it('事件读回来之后就有时间窗', async () => {
    renderSection();
    await screen.findByTestId('world-map');
    expect(screen.getByTestId('map-timeline')).toBeTruthy();
    expect(screen.getByTestId('map-timeline-loaded').textContent).toBe('1');
  });

  it('事件为空时不画时间窗（没有可回放的东西）', async () => {
    renderSection({ events: readyRows([]) });
    await screen.findByTestId('world-map');
    expect(screen.queryByTestId('map-timeline')).toBeNull();
  });

  it('物质层的区域计数传到地图格子上的六类标记', async () => {
    renderSection({
      material: async () =>
        materialView({
          regions: [
            regionMaterial(),
            regionMaterial({
              region: REGION_B,
              region_name: '北坡',
              parcel_count: 0,
              structure_count: 0,
              field_count: 0,
              herd_count: 0,
              deposit_count: 0,
              vehicle_count: 0,
            }),
          ],
        }),
    });
    await screen.findByTestId('world-map');
    const overlay = await screen.findByTestId(`world-map-material-${REGION_A}`);
    expect(overlay.querySelectorAll('.map__material-item')).toHaveLength(6);
    expect(screen.getByTestId(`world-map-material-${REGION_A}-structures`).textContent).toBe('2');
    expect(screen.getByTestId(`world-map-material-${REGION_A}-deposits`).textContent).toBe('1');
    // 六类全 0 的区不画叠层：那里确实没有物质实体。
    expect(screen.queryByTestId(`world-map-material-${REGION_B}`)).toBeNull();
    expect(screen.getByTestId('world-map-legend-material')).toBeTruthy();
  });

  it('物质层读不出来时地图照画，只在图例里说明叠层缺席', async () => {
    renderSection({
      material: async () => {
        throw new Error('物质层没有响应');
      },
    });
    await screen.findByTestId('world-map');
    expect(screen.queryByTestId(`world-map-material-${REGION_A}`)).toBeNull();
    expect(screen.getByTestId('world-map-legend').textContent).toContain('物质层读不出来');
  });

  it('「只看这一区的事件」把区名连同区间 id 一起交给事件分区', async () => {
    const onOpenEvents = vi.fn();
    renderSection({ onOpenEvents });
    await screen.findByTestId('world-map');
    fireEvent.click(screen.getByTestId(`world-map-region-${REGION_A}`));

    fireEvent.click(screen.getByTestId('map-detail-filter-events'));

    expect(onOpenEvents).toHaveBeenCalledTimes(1);
    const filter = onOpenEvents.mock.calls[0][0] as EventPlaceFilter;
    expect(filter.label).toBe('河湾');
    // 区域自己与区内每个地点都要在：否则点了区名会漏掉城里的交易。
    expect(filter.ids).toContain(REGION_A);
    expect(filter.ids).toContain(LOC_A);
  });
});
