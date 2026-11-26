/**
 * 「地图」分区：一级级往下看——世界 → 区域 → 地点。
 *
 * ## 三级，不是无限套娃
 *
 * 模型给得出三级，界面就只做三级：
 *
 * 1. **世界**：`Region` 有栅格地址 `(x, y)`，所以能画成可缩放的格子图。
 * 2. **区域**：`Location` **没有坐标**，只有所属 region。区级图据此把地点排成一圈
 *    （声明过的抽象，不是地图），连线只表示「这两地之间有一条已探明路线」。
 * 3. **地点**：居民、市场货架、作坊、建筑、路线、事件。建筑现在有了读模型
 *    （文化层：等级 + 生命周期相），但没有种类也没有住户，居民也只挂在地点上——
 *    「房子里面的」模型里没有，界面上就写没有。
 *
 * 再往下没有第四级，也没有「国界」：`Polity` 只有国库，`Faction` 只有名字与
 * 强度，全 state 没有 region → polity 的归属表。所以第二级叫「区域」而不是「国家」，
 * 界面上不能画出不存在的领土。
 *
 * ## 三个来源 + 三个补充来源
 *
 * 骨架来自 `world_state_view(geography)`（区域、地点、市场状态）。谁在哪来自
 * `being_list`，发生了什么来自 `event_feed`——这两条由容器持有，地图不发。
 * 下钻之后才需要的补充数据按需再读：
 *
 * - `world_layer_view(exploration)` → 已探明路线（`RouteRow.from/to` 是 **location** id）。
 * - `world_state_view(economy)` → 市场货架（`MarketRow`）。
 * - `world_layer_view(industry)` → 作坊（`WorkshopRow`）。
 * - `world_layer_view(culture)` → 建筑（`BuildingRow`，只在地点级读）。
 *
 * 三条都是**补充**：读不出来只让用到它的那一块说「读不出来」，其余照常显示；
 * 缺了补充数据，地图仍然是一张能看的地图。
 *
 * ## 事件归属：地点是事件自己记下的（JOB-0087）
 *
 * `EventRow` 从 JOB-0087 起带 `place_id / place_name`：内核在**写入那一刻**把地点记进
 * 信封，读侧不再按 subject 的当前位置倒推——人走开以后，倒推会把「当时在渡口」写成
 * 「现在在渡口」。所以归属只要照 `place_id` 查这张地理表：
 *
 * - `place_id` 是一个 location ⇒ 归到它所在的区；
 * - `place_id` 是一个 region ⇒ 归到那个区（事件只能定位到区域一级）；
 * - `place_id` 为 null ⇒ 事件本身与地点无关（派系政令、整场战争），**不算**归属失败；
 * - `place_id` 不在这页地理里 ⇒ 归不了区（例如事件发生在别的星球切片）。
 *
 * 界面上必须把两种「不在图上」分开写，否则读者会以为是界面漏了。
 * 另外这里只有**已加载的那一页**事件（`event_feed` 分页），所以计数是「本页」。
 *
 * ## 空、读不出来、没有世界
 *
 * 三件事分开：没有世界不发请求；请求失败给错误态与重试；成功但 regions 为空是
 * 「这个世界还没有区域」，不是故障。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type {
  BeingRow,
  BuildingRow,
  CultureView,
  EconomyView,
  EventRow,
  ExplorationView,
  GeographyView,
  IndustryView,
  LayerView,
  LocationRow,
  MaterialView,
  RegionMaterialRow,
  RegionRow,
  WorkshopRow,
  WorldSummary,
} from '@worldcreation/contracts';

import { EmptyState } from '../theme/EmptyState';
import { ErrorState } from '../theme/ErrorState';
import { LoadingState } from '../theme/LoadingState';
import type { PanelState } from '../pages/useProjectionPanel';
import type { ProjectionFailure } from '../projection/errors';
import { explainStateViewError, type StateViewFailure } from '../state/errors';
import type { StateViewClient } from '../state/client';
import {
  createTauriEntityHistoryClient,
  type EntityHistoryClient,
} from '../state/history/client';
import { explainLayerViewError } from '../views/errors';
import type { LayerViewClient } from '../views/client';
import { LocationInterior, type LayerReadState } from './LocationInterior';
import { MapTimeline } from './MapTimeline';
import { RegionMap } from './RegionMap';
import { LocationAside, RegionAside } from './mapAside';
import {
  MAP_LEVEL_WORLD,
  asLiteral,
  displayName,
  drillToLocation,
  drillToRegion,
  groupRoutesByRegionPair,
  indexRoutes,
  levelTrail,
  routesOfLocation,
  routesOfRegion,
  type MapLevel,
  type RouteIndex,
} from './mapDrill';
import { WorldMap, type MaterialOverlayState } from './WorldMap';
import { eventsInWindow, tickRange, type TickWindow } from './mapReplay';
import { placeFilterForLocation, placeFilterForRegion, type EventPlaceFilter } from '../pages/world/eventPlace';
import './map.css';

/** 地理层的加载状态。 */
export type GeographyPhase =
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly view: GeographyView; readonly tick: string }
  | { readonly status: 'error'; readonly failure: StateViewFailure };

/**
 * 读地理层。
 *
 * 与 `StateViewPanel` 不共用缓存：那个容器按层缓存、供四层页签切换；这里只读
 * 一层，页面切走就重新读一次——地图最怕的是拿着一份旧快照说「现在是这样」。
 */
export function useGeographyView(
  client: StateViewClient,
  worldId: string | null,
  /**
   * 只有这一分区可见时才读。
   *
   * 页签全是常挂载的（切走只 `hidden`），若这里无条件请求，每次切世界都会多一次
   * 地理层 IPC，而读者可能一眼都没看地图。关掉时不发请求、状态停在 loading；
   * 一打开就重新读一份**当前**快照——地图最不该拿旧快照说「现在是这样」。
   */
  enabled = true,
): { readonly phase: GeographyPhase; readonly reload: () => void } {
  const [nonce, setNonce] = useState(0);
  const [phase, setPhase] = useState<GeographyPhase>({ status: 'loading' });
  const tokenRef = useRef(0);

  useEffect(() => {
    if (worldId === null || !enabled) {
      tokenRef.current += 1;
      setPhase({ status: 'loading' });
      return undefined;
    }
    const token = (tokenRef.current += 1);
    setPhase({ status: 'loading' });
    void (async () => {
      try {
        const answer = await client.view('geography', { worldId });
        if (tokenRef.current !== token) {
          return;
        }
        setPhase({ status: 'ready', view: answer.view, tick: answer.tick });
      } catch (error) {
        if (tokenRef.current !== token) {
          return;
        }
        setPhase({ status: 'error', failure: explainStateViewError(error) });
      }
    })();
    return undefined;
  }, [client, worldId, nonce, enabled]);

  const reload = useCallback(() => {
    setNonce((value) => value + 1);
  }, []);

  return { phase, reload };
}

/** 一次补充读取的回答：视图 + 它自己的 tick。 */
export interface ViewAnswer<T> {
  readonly view: T;
  readonly tick: string;
}

/**
 * 补充数据的读取状态。
 *
 * `idle` 与 `loading` 分开：前者是「这一级/这一分区还用不到它」，后者是「正在读」。
 * 把还没轮到读的东西显示成「正在读…」会让读者以为界面卡住了。
 */
export type DeferredPhase<T> =
  | { readonly status: 'idle' }
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly view: T; readonly tick: string }
  | { readonly status: 'error'; readonly failure: ProjectionFailure };

/**
 * 按需读一份补充视图。
 *
 * `read` 必须是稳定引用（调用方用 `useCallback`），否则每次渲染都会重发一次请求。
 * `enabled = false` 时不发请求、状态回到 `idle`。
 */
export function useDeferredView<T>(
  read: ((worldId: string) => Promise<ViewAnswer<T>>) | null,
  worldId: string | null,
  enabled: boolean,
): { readonly phase: DeferredPhase<T>; readonly reload: () => void } {
  const [nonce, setNonce] = useState(0);
  const [phase, setPhase] = useState<DeferredPhase<T>>({ status: 'idle' });
  const tokenRef = useRef(0);

  useEffect(() => {
    if (read === null || worldId === null || !enabled) {
      tokenRef.current += 1;
      setPhase({ status: 'idle' });
      return undefined;
    }
    const token = (tokenRef.current += 1);
    setPhase({ status: 'loading' });
    void (async () => {
      try {
        const answer = await read(worldId);
        if (tokenRef.current !== token) {
          return;
        }
        setPhase({ status: 'ready', view: answer.view, tick: answer.tick });
      } catch (error) {
        if (tokenRef.current !== token) {
          return;
        }
        setPhase({ status: 'error', failure: explainLayerViewError(error) });
      }
    })();
    return undefined;
  }, [read, worldId, nonce, enabled]);

  const reload = useCallback(() => {
    setNonce((value) => value + 1);
  }, []);

  return { phase, reload };
}

/** 补充视图的三态映射成地点内部能显示的三态。 */
function readState(status: DeferredPhase<unknown>['status']): LayerReadState {
  if (status === 'ready') {
    return 'ready';
  }
  if (status === 'error') {
    return 'error';
  }
  return 'loading';
}

/**
 * 谁在哪：`location.id → 活着的 being id 集合`。
 *
 * 只收活着的：死人还留在 `being_list` 里（那一列有 `alive`），把死者算进
 * 「这一区住着谁」会让地图与世界的说法对不上。
 */
export function aliveBeingsByLocation(
  beings: readonly BeingRow[],
): ReadonlyMap<string, readonly BeingRow[]> {
  const map = new Map<string, BeingRow[]>();
  for (const being of beings) {
    if (!being.alive) {
      continue;
    }
    const bucket = map.get(being.location_id);
    if (bucket === undefined) {
      map.set(being.location_id, [being]);
    } else {
      bucket.push(being);
    }
  }
  return map;
}

/** 事件归属的结果：区域 id → 事件行，另加两种「不在图上」的条数。 */
export interface EventAttribution {
  readonly byRegion: ReadonlyMap<string, readonly EventRow[]>;
  /** 事件记下的地点不在这页地理里：归不了区，但事件本身是站得住的。 */
  readonly unplaced: number;
  /** 事件本身与地点无关（`place_id` 为 null）：派系政令、整场战争这一类。 */
  readonly placeless: number;
}

/**
 * 把事件归到区域（见文件头：照事件自己记下的 `place_id` 归，不倒推 subject 位置）。
 *
 * `worldId` 可选，只用来说明「地点不在这一页」是不是因为世界切片变了：不给也不影响归属。
 */
export function attributeEvents(
  events: readonly EventRow[],
  regions: readonly RegionRow[],
  locations: readonly LocationRow[],
): EventAttribution {
  const regionOfLocation = new Map<string, string>();
  for (const location of locations) {
    regionOfLocation.set(location.id, location.region);
  }
  const knownRegions = new Set(regions.map((region) => region.id));

  const byRegion = new Map<string, EventRow[]>();
  let unplaced = 0;
  let placeless = 0;
  for (const event of events) {
    const place = event.place_id?.trim() ?? '';
    if (place === '') {
      placeless += 1;
      continue;
    }
    const regionId = regionOfLocation.get(place) ?? (knownRegions.has(place) ? place : undefined);
    if (regionId === undefined || !knownRegions.has(regionId)) {
      unplaced += 1;
      continue;
    }
    const bucket = byRegion.get(regionId);
    if (bucket === undefined) {
      byRegion.set(regionId, [event]);
    } else {
      bucket.push(event);
    }
  }
  return { byRegion, unplaced, placeless };
}

/** 栅格尺寸：声明值与实际坐标取大者（payload 不自洽时也不把区域藏到图外）。 */
export function gridSize(regions: readonly RegionRow[], declaredColumns: number, declaredRows: number): {
  columns: number;
  rows: number;
} {
  let maxX = -1;
  let maxY = -1;
  for (const region of regions) {
    if (Number.isFinite(region.x)) {
      maxX = Math.max(maxX, region.x);
    }
    if (Number.isFinite(region.y)) {
      maxY = Math.max(maxY, region.y);
    }
  }
  const columns = Math.max(Number.isFinite(declaredColumns) ? Math.trunc(declaredColumns) : 0, maxX + 1);
  const rows = Math.max(Number.isFinite(declaredRows) ? Math.trunc(declaredRows) : 0, maxY + 1);
  return { columns: Math.max(0, columns), rows: Math.max(0, rows) };
}

const EMPTY_WORLDS: readonly WorldSummary[] = [];
const EMPTY_BEINGS: readonly BeingRow[] = [];
const EMPTY_EVENTS: readonly EventRow[] = [];
const EMPTY_LOCATIONS: readonly LocationRow[] = [];
const EMPTY_ROUTE_INDEX: RouteIndex = { drawable: [], unknownEnds: 0, selfJoins: 0 };

export interface MapSectionProps {
  readonly client: StateViewClient;
  /**
   * 分层视图客户端：路线、作坊要用它。
   *
   * 可选——不给就退化成「只有地理层的地图」，下钻照常，只是路线与作坊那两块
   * 显示读不出来。这样地图不因为一个补充来源缺失就整块消失。
   */
  readonly layerClient?: LayerViewClient;
  readonly worldId: string | null;
  readonly beings: PanelState<BeingRow>;
  readonly events: PanelState<EventRow>;
  /**
   * `list_worlds` 的结果与切换回调：地图头部的「星球」一行就是它们。
   *
   * 可选——不给就只画地图、不画星球行，这样地图仍能单独用在别的容器里
   * （测试与预览壳就不必造一份世界列表）。
   */
  readonly worlds?: readonly WorldSummary[];
  readonly onSelectWorld?: (worldId: string) => void;
  /**
   * 「在事件分区看全部」：整页唯一的全量事件入口在「事件」分区。
   *
   * 带一个可选的地点筛选：地图里选中的区或地点，跳过去时把筛选一起带上，
   * 否则读者到了事件区还得自己再找一遍刚才看的东西。
   */
  readonly onOpenEvents: (filter?: EventPlaceFilter) => void;
  /** 这一分区是否正被看着；false 时不读地理层。 */
  readonly active?: boolean;
  /**
   * 实体履历的读口（JOB-0109）。
   *
   * 可选：不给就用宿主命令 `entity_history` 的真客户端（绑当前世界）；测试塞桩客户端。
   * 没有世界（`worldId` 为 null）时不造客户端——没世界可查，按钮也不该亮着。
   */
  readonly historyClient?: EntityHistoryClient;
}

export function MapSection({
  client,
  layerClient,
  worldId,
  beings,
  events,
  worlds = EMPTY_WORLDS,
  onSelectWorld,
  onOpenEvents,
  active = true,
  historyClient,
}: MapSectionProps) {
  const { phase, reload } = useGeographyView(client, worldId, active);

  const [level, setLevel] = useState<MapLevel>(MAP_LEVEL_WORLD);
  const [selectedRegionId, setSelectedRegionId] = useState<string | null>(null);
  const [selectedLocationId, setSelectedLocationId] = useState<string | null>(null);
  /**
   * 时间窗。`null` 是「全部时间」——默认不筛，读者不应该一进地图就先看到被裁过的计数。
   */
  const [window, setWindow] = useState<TickWindow | null>(null);

  // 未就绪时用一个**同一个**空数组，而不是每次渲染新造的字面量：下面几个 useMemo
  // 拿它当依赖，每渲染换一个引用就是白算一遍。
  const beingRows = beings.status === 'ready' ? beings.rows : EMPTY_BEINGS;
  const loadedEvents = events.status === 'ready' ? events.rows : EMPTY_EVENTS;

  /*
   * 窗口可能比已加载的区间更宽（换世界、翻页之后旧窗口就过期了）。这时不 reset
   * state（那会与渲染赛跑），而是把它当「全部时间」处理——过期窗口筛出来的空图，
   * 读者会以为是没事件。
   */
  const loadedRange = useMemo(() => tickRange(loadedEvents), [loadedEvents]);
  const effectiveWindow: TickWindow | null =
    window === null || loadedRange === null
      ? null
      : window.to < loadedRange.from || window.from > loadedRange.to
        ? null
        : window;
  const eventRows = useMemo(
    () => eventsInWindow(loadedEvents, effectiveWindow),
    [loadedEvents, effectiveWindow],
  );

  /*
   * 履历读口：注入的优先（测试与预览壳），否则用一个绑当前世界的真客户端。
   * 换世界时重建，避免拿着旧世界的客户端去问新世界。
   */
  const effectiveHistoryClient = useMemo(
    () => historyClient ?? (worldId === null ? undefined : createTauriEntityHistoryClient(worldId)),
    [historyClient, worldId],
  );

  const view = phase.status === 'ready' ? phase.view : null;
  const locationRows = view === null ? EMPTY_LOCATIONS : view.locations;

  const attribution = useMemo(
    () =>
      view === null
        ? { byRegion: new Map<string, readonly EventRow[]>(), unplaced: 0, placeless: 0 }
        : attributeEvents(eventRows, view.regions, view.locations),
    [view, eventRows, beingRows],
  );

  const activityByRegion = useMemo(() => {
    const map = new Map<string, number>();
    for (const [regionId, rows] of attribution.byRegion) {
      map.set(regionId, rows.length);
    }
    return map;
  }, [attribution]);

  const locationsByRegion = useMemo(() => {
    const map = new Map<string, LocationRow[]>();
    for (const location of locationRows) {
      const bucket = map.get(location.region);
      if (bucket === undefined) {
        map.set(location.region, [location]);
      } else {
        bucket.push(location);
      }
    }
    return map;
  }, [locationRows]);

  /**
   * 路线：`world_layer_view(exploration)`。
   *
   * 这一条不是「下钻才需要」——世界级也要画区与区之间的线，所以只要这一分区可见
   * 就读。读不出来时地图照常，只是没有线。
   */
  const readExploration = useCallback(
    async (id: string): Promise<ViewAnswer<LayerView>> => {
      if (layerClient === undefined) {
        throw new Error('地图没有拿到分层视图客户端');
      }
      const dto = await layerClient.layerView({ worldId: id, layer: 'exploration' });
      return { view: dto.view, tick: dto.tick };
    },
    [layerClient],
  );
  const exploration = useDeferredView(
    layerClient === undefined ? null : readExploration,
    worldId,
    active,
  );

  /** 市场只在「地点」这一级用到，所以只在这一级读。 */
  const atLocation = level.kind === 'location';
  const readEconomy = useCallback(
    async (id: string): Promise<ViewAnswer<EconomyView>> => {
      const answer = await client.view('economy', { worldId: id });
      return { view: answer.view, tick: answer.tick };
    },
    [client],
  );
  const economy = useDeferredView(readEconomy, worldId, active && atLocation);

  /** 作坊同样是地点级的东西。 */
  const readIndustry = useCallback(
    async (id: string): Promise<ViewAnswer<LayerView>> => {
      if (layerClient === undefined) {
        throw new Error('地图没有拿到分层视图客户端');
      }
      const dto = await layerClient.layerView({ worldId: id, layer: 'industry' });
      return { view: dto.view, tick: dto.tick };
    },
    [layerClient],
  );
  const industry = useDeferredView(
    layerClient === undefined ? null : readIndustry,
    worldId,
    active && atLocation,
  );

  /** 建筑同样是地点级的东西：文化层只在「地点」这一级读。 */
  const readCulture = useCallback(
    async (id: string): Promise<ViewAnswer<LayerView>> => {
      if (layerClient === undefined) {
        throw new Error('地图没有拿到分层视图客户端');
      }
      const dto = await layerClient.layerView({ worldId: id, layer: 'culture' });
      return { view: dto.view, tick: dto.tick };
    },
    [layerClient],
  );
  const culture = useDeferredView(
    layerClient === undefined ? null : readCulture,
    worldId,
    active && atLocation,
  );

  /**
   * 物质层：世界级画格子上的六类计数，地点级给该地点的物质计数与作品种类分组。
   *
   * 两级都要用，所以这一分区可见就读一次；读不出来只让物质叠层缺席，
   * 地图与地点面板其余部分照常。
   */
  const readMaterial = useCallback(
    async (id: string): Promise<ViewAnswer<MaterialView>> => {
      const answer = await client.view('material', { worldId: id });
      return { view: answer.view, tick: answer.tick };
    },
    [client],
  );
  const materialLayer = useDeferredView(readMaterial, worldId, active);

  // 钩子必须排在早退出之前：物质层没读到只是叠层缺席，不影响地图还能不能画。
  const materialView = materialLayer.phase.status === 'ready' ? materialLayer.phase.view : null;
  /** 区域 id → 物质汇总行。读不出来或还没读到时是空表：地图自己知道不画。 */
  const materialByRegion = useMemo(() => {
    const map = new Map<string, RegionMaterialRow>();
    if (materialView === null) {
      return map;
    }
    for (const row of materialView.regions) {
      map.set(row.region, row);
    }
    return map;
  }, [materialView]);
  const materialState: MaterialOverlayState = materialLayer.phase.status;

  const routeIndex = useMemo<RouteIndex>(() => {
    if (exploration.phase.status !== 'ready') {
      return EMPTY_ROUTE_INDEX;
    }
    const routes = (exploration.phase.view as ExplorationView).routes;
    if (!Array.isArray(routes)) {
      return EMPTY_ROUTE_INDEX;
    }
    return indexRoutes(routes, locationRows);
  }, [exploration.phase, locationRows]);

  if (phase.status === 'loading') {
    return (
      <section className="panel map-panel" data-testid="map-panel">
        <h2>地图</h2>
        <LoadingState title="正在读地理层…" compact testId="map-loading" />
      </section>
    );
  }

  if (phase.status === 'error') {
    return (
      <section className="panel map-panel" data-testid="map-panel">
        <h2>地图</h2>
        <ErrorState
          title={phase.failure.title}
          code={phase.failure.code ?? '（无稳定码）'}
          message={phase.failure.explanation}
          recovery={phase.failure.recovery}
          onRetry={reload}
          retryLabel="重新读取地图"
          testId="map-error"
        />
      </section>
    );
  }

  const geography = phase.view;

  if (geography.regions.length === 0) {
    return (
      <div className="map-panel" data-testid="map-panel">
        <section className="map-panel__head panel">
          <h2>地图</h2>
          <p className="panel__note">
            <code>world_state_view</code> 的 <code>geography</code> 层，tick {phase.tick}。
          </p>
        </section>
        <section className="panel" data-testid="map-empty">
          <EmptyState
            title="这个世界还没有区域"
            description="这是空，不是读不出来：宿主已经回答了地理层，只是模型里还没有任何 region。"
            hint="有区域之后，这里会出现一张可缩放的图，并且能一级级往下钻到地点。"
            testId="map-empty-state"
          />
        </section>
      </div>
    );
  }

  const { columns, rows } = gridSize(geography.regions, geography.grid_columns, geography.grid_rows);

  const regionNames = new Map<string, string>();
  for (const region of geography.regions) {
    regionNames.set(region.id, displayName(region.name, region.id));
  }
  const locationNames = new Map<string, string>();
  for (const location of geography.locations) {
    locationNames.set(location.id, displayName(location.name, location.id));
  }

  /*
   * 区域在刷新后可能已经不在了。这时不 reset state（那会与渲染赛跑），而是把
   * 「有效层级」降回世界级——画面与面包屑用的是同一个 effectiveLevel。
   */
  const currentRegion =
    level.kind === 'world'
      ? null
      : (geography.regions.find((region) => region.id === level.regionId) ?? null);
  const effectiveLevel: MapLevel =
    level.kind !== 'world' && currentRegion === null ? MAP_LEVEL_WORLD : level;
  const currentLocation =
    effectiveLevel.kind === 'location'
      ? (geography.locations.find((location) => location.id === effectiveLevel.locationId) ?? null)
      : null;
  const effectiveLevelFinal: MapLevel =
    effectiveLevel.kind === 'location' && currentLocation === null ? MAP_LEVEL_WORLD : effectiveLevel;

  const trail = levelTrail(effectiveLevelFinal, geography.regions, geography.locations);

  const selectedRegion =
    selectedRegionId === null
      ? null
      : (geography.regions.find((region) => region.id === selectedRegionId) ?? null);
  const selectedLocations =
    selectedRegion === null ? EMPTY_LOCATIONS : (locationsByRegion.get(selectedRegion.id) ?? EMPTY_LOCATIONS);
  const selectedEvents =
    selectedRegion === null ? [] : (attribution.byRegion.get(selectedRegion.id) ?? []);
  const selectedBeings = selectedLocations.reduce(
    (total, location) => total + (aliveBeingsByLocationRows(beingRows, location.id)?.length ?? 0),
    0,
  );

  const routePairs = groupRoutesByRegionPair(routeIndex.drawable);

  /** 面包屑：每一级都能点回去；最后一级是「你现在在这」。 */
  const crumbs = (
    <nav className="map-crumbs" data-testid="map-crumbs" aria-label="地图层级">
      {trail.map((crumb, index) => {
        const isLast = index === trail.length - 1;
        return (
          <span className="map-crumbs__item" key={`${crumb.level.kind}-${index}`}>
            {isLast ? (
              <span
                className="map-crumbs__current"
                data-testid={`map-crumb-${crumb.level.kind}`}
                aria-current="page"
              >
                {crumb.label}
              </span>
            ) : (
              <>
                <button
                  type="button"
                  className="map-crumbs__button"
                  data-testid={`map-crumb-${crumb.level.kind}`}
                  onClick={() => {
                    setLevel(crumb.level);
                  }}
                >
                  {crumb.label}
                </button>
                <span className="map-crumbs__sep" aria-hidden="true">
                  /
                </span>
              </>
            )}
          </span>
        );
      })}
    </nav>
  );

  const planets = worlds.length > 0 && onSelectWorld !== undefined ? (
    <div className="map-planets" data-testid="map-planets" role="group" aria-label="星球">
      <span className="map-planets__label">星球</span>
      {worlds.map((world) => {
        const current = world.world_id === worldId;
        return (
          <button
            key={world.world_id}
            type="button"
            className={`map-planets__item${current ? ' map-planets__item--current' : ''}`}
            data-testid={`map-planet-${world.world_id}`}
            aria-pressed={current}
            onClick={() => {
              if (!current) {
                onSelectWorld(world.world_id);
              }
            }}
          >
            <span className="map-planets__name">{world.name}</span>
            <span className="map-planets__tick">tick {world.tick}</span>
          </button>
        );
      })}
      <p className="map-planets__note">
        换一颗星球就是换一个世界：地图、事件、人口全部按新世界的 <code>world_id</code> 重读。
      </p>
    </div>
  ) : null;

  const timeline =
    events.status === 'ready' && loadedEvents.length > 0 ? (
      <MapTimeline events={loadedEvents} window={effectiveWindow} onChange={setWindow} />
    ) : null;

  const head = (
    <section className="map-panel__head panel">
      <h2>地图</h2>
      {crumbs}
      <p className="panel__note">
        <code>world_state_view</code> 的 <code>geography</code> 层，tick {phase.tick}。坐标是
        <strong>栅格地址</strong>（原点左上、一格一个 region），不是经纬度。往下钻：
        世界 → 区域 → 地点；每往下一级只读那一级真正需要的补充数据，读不出来就只缺那一块。
      </p>
      {planets}
      {timeline}
    </section>
  );

  if (effectiveLevelFinal.kind === 'world') {
    return (
      <div className="map-panel" data-testid="map-panel">
        {head}
        <div className="map-panel__grid">
          <WorldMap
            regions={geography.regions}
            locations={geography.locations}
            columns={columns}
            rows={rows}
            selectedRegionId={selectedRegionId}
            onSelectRegion={(regionId) => {
              setSelectedRegionId((current) => (current === regionId ? null : regionId));
            }}
            activityByRegion={activityByRegion}
            routePairs={routePairs}
            flowPairs={geography.flows}
            materialByRegion={materialByRegion}
            materialState={materialState}
          />

          <aside className="map-detail" data-testid="map-detail" aria-label="选中区域">
            {selectedRegion === null ? (
              <div className="map-detail__empty" data-testid="map-detail-empty">
                <p className="map-detail__empty-title">还没选区域</p>
                <p className="map-detail__empty-why">
                  在地图上点一格，这里显示它的坐标、气候编号、食物容量、地点清单与归属事件。
                  格子也可以按 Tab 聚焦、用 Enter 选中，选中后可以进到这一区的内部。
                </p>
              </div>
            ) : (
              <>
                <header className="map-detail__head">
                  <p className="map-detail__coords" data-testid="map-detail-coords">
                    坐标 {selectedRegion.x}, {selectedRegion.y}
                  </p>
                  <h3 data-testid="map-detail-name">
                    {displayName(selectedRegion.name, selectedRegion.id)}
                  </h3>
                  <p className="map-detail__id" data-testid="map-detail-id">
                    {selectedRegion.id}
                  </p>
                </header>

                <dl className="map-detail__facts" data-testid="map-detail-facts">
                  <div>
                    <dt>气候编号</dt>
                    <dd>{asLiteral(selectedRegion.climate_code)}</dd>
                  </div>
                  <div>
                    <dt>食物容量</dt>
                    <dd>{asLiteral(selectedRegion.food_capacity_g)} 克</dd>
                  </div>
                  <div>
                    <dt>地点数</dt>
                    <dd>{asLiteral(selectedRegion.location_count)}</dd>
                  </div>
                  <div>
                    <dt>活人</dt>
                    <dd data-testid="map-detail-beings">
                      {asLiteral(selectedRegion.alive_beings)}
                      {beings.status === 'ready' ? `（本页 ${selectedBeings}）` : ''}
                    </dd>
                  </div>
                </dl>

                <h4 className="map-detail__title">地点</h4>
                {selectedLocations.length === 0 ? (
                  <p className="map-detail__none" data-testid="map-detail-no-locations">
                    这一区还没有登记地点。
                  </p>
                ) : (
                  <ul className="map-detail__locations" data-testid="map-detail-locations">
                    {selectedLocations.map((location) => (
                      <li key={location.id} data-testid={`map-detail-location-${location.id}`}>
                        <span className="map-detail__loc-name">
                          {displayName(location.name, location.id)}
                        </span>
                        <span className="map-detail__loc-nums">
                          活人 {asLiteral(location.alive_beings)} · 食物{' '}
                          {asLiteral(location.food_stock_g)}/{asLiteral(location.food_capacity_g)} 克
                        </span>
                        {location.has_market ? (
                          <span className="map-detail__market">
                            有市场{location.chartered_at === null ? '' : `（挂牌于 tick ${location.chartered_at}）`}
                          </span>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                )}

                <button
                  type="button"
                  className="button button--small"
                  data-testid="map-detail-enter-region"
                  onClick={() => {
                    setLevel(drillToRegion(selectedRegion.id));
                    setSelectedLocationId(null);
                  }}
                >
                  进入这一区 ›
                </button>

                <h4 className="map-detail__title">
                  归属事件
                  <span className="map-detail__count" data-testid="map-detail-event-count">
                    {events.status === 'ready' ? selectedEvents.length : '—'}
                  </span>
                </h4>
                <p className="map-detail__caveat" data-testid="map-detail-caveat">
                  地点是事件<strong>写入时</strong>记下的（内核在提交那一刻读世界状态填进信封），
                  不是按事后的位置猜的。含本区以及区内地点上发生的事，也只含
                  <strong>{effectiveWindow === null ? '已加载的这一页' : '时间窗内的已加载'}</strong>事件。
                  {attribution.placeless > 0
                    ? ` 本页另有 ${asLiteral(attribution.placeless)} 条事件与地点无关。`
                    : ''}
                  {attribution.unplaced > 0
                    ? ` 另有 ${asLiteral(attribution.unplaced)} 条记录的地点不在这页地理里。`
                    : ''}
                </p>

                {events.status !== 'ready' ? (
                  <p className="map-detail__none" data-testid="map-detail-events-unavailable">
                    事件投影现在不可读（{events.status}），所以这里不列事件——
                    读不出来和「没有事件」是两件事。
                  </p>
                ) : selectedEvents.length === 0 ? (
                  <p className="map-detail__none" data-testid="map-detail-no-events">
                    本页没有归属到这一区的事件。
                  </p>
                ) : (
                  <ul className="map-detail__events" data-testid="map-detail-events">
                    {selectedEvents.slice(0, 8).map((event) => (
                      <li key={event.sequence} data-testid={`map-detail-event-${event.sequence}`}>
                        <span className="map-detail__event-tick">tick {event.tick}</span>
                        <span className="map-detail__event-kind">{event.kind}</span>
                        <span className="map-detail__event-summary">{event.summary}</span>
                      </li>
                    ))}
                  </ul>
                )}

                <div className="map-detail__actions">
                  <button
                    type="button"
                    className="button button--small"
                    data-testid="map-detail-filter-events"
                    onClick={() => {
                      onOpenEvents(
                        placeFilterForRegion(
                          selectedRegion,
                          selectedLocations,
                          displayName(selectedRegion.name, selectedRegion.id),
                        ),
                      );
                    }}
                  >
                    只看这一区的事件
                  </button>
                  <button
                    type="button"
                    className="button button--small"
                    data-testid="map-detail-open-events"
                    onClick={() => {
                      onOpenEvents();
                    }}
                  >
                    在事件分区看全部
                  </button>
                </div>
              </>
            )}
          </aside>
        </div>
      </div>
    );
  }

  if (effectiveLevelFinal.kind === 'region' && currentRegion !== null) {
    const regionLocations = locationsByRegion.get(currentRegion.id) ?? EMPTY_LOCATIONS;
    const regionRoutes = routesOfRegion(routeIndex, currentRegion.id);
    const routeCountByLocation = new Map<string, number>();
    for (const entry of regionRoutes) {
      for (const locationId of [entry.fromLocation, entry.toLocation]) {
        routeCountByLocation.set(locationId, (routeCountByLocation.get(locationId) ?? 0) + 1);
      }
    }
    const externalRouteCount = regionRoutes.filter(
      (entry) => entry.fromRegion !== currentRegion.id || entry.toRegion !== currentRegion.id,
    ).length;
    const selectedLocation =
      selectedLocationId === null
        ? null
        : (regionLocations.find((location) => location.id === selectedLocationId) ?? null);

    return (
      <div className="map-panel" data-testid="map-panel">
        {head}
        <div className="map-panel__grid">
          <RegionMap
            region={currentRegion}
            locations={regionLocations}
            routes={regionRoutes}
            regionNames={regionNames}
            selectedLocationId={selectedLocationId}
            onSelectLocation={(locationId) => {
              setSelectedLocationId((current) => (current === locationId ? null : locationId));
            }}
            onDrillLocation={(locationId) => {
              setLevel(drillToLocation(currentRegion.id, locationId));
              setSelectedLocationId(locationId);
            }}
          />
          <RegionAside
            region={currentRegion}
            locations={regionLocations}
            externalRouteCount={externalRouteCount}
            selected={selectedLocation}
            routeCountByLocation={routeCountByLocation}
            onDrillLocation={(locationId) => {
              setLevel(drillToLocation(currentRegion.id, locationId));
              setSelectedLocationId(locationId);
            }}
          />
        </div>
      </div>
    );
  }

  if (effectiveLevelFinal.kind !== 'location' || currentLocation === null) {
    // 理论到不了：world 与 region 都已在上面返回。给一句可读的兜底，不用断言硬闯。
    return (
      <div className="map-panel" data-testid="map-panel">
        {head}
        <section className="panel">
          <p className="map-detail__none" data-testid="map-level-unknown">
            这一级的地图画不出来：层级状态与数据对不上。
          </p>
        </section>
      </div>
    );
  }
  const location = currentLocation;
  const regionOfLocation =
    geography.regions.find((region) => region.id === location.region) ?? null;
  const locationBeings =
    beings.status === 'ready'
      ? (aliveBeingsByLocation(beingRows).get(location.id) ?? EMPTY_BEINGS)
      : null;
  const locationRoutes = routesOfLocation(routeIndex, location.id);

  const market =
    economy.phase.status === 'ready'
      ? ((economy.phase.view as EconomyView).markets.find(
          (row) => row.location === location.id,
        ) ?? null)
      : null;
  const workshops =
    industry.phase.status === 'ready'
      ? (industry.phase.view as IndustryView).workshops.filter(
          (row: WorkshopRow) => row.location === location.id,
        )
      : null;
  const buildings =
    culture.phase.status === 'ready'
      ? (culture.phase.view as CultureView).buildings.filter(
          (row: BuildingRow) => row.location === location.id,
        )
      : null;

  const locationMaterial =
    materialView === null
      ? null
      : (materialView.locations.find((row) => row.location === location.id) ?? null);

  const locationEvents: readonly EventRow[] | null =
    events.status !== 'ready'
      ? null
      : eventRows.filter((event) => (event.place_id ?? '').trim() === location.id);

  return (
    <div className="map-panel" data-testid="map-panel">
      {head}
      <div className="map-panel__grid">
        <LocationInterior
          location={location}
          region={regionOfLocation}
          beings={locationBeings}
          economy={readState(economy.phase.status)}
          market={market}
          industry={readState(industry.phase.status)}
          workshops={workshops}
          culture={readState(culture.phase.status)}
          buildings={buildings}
          material={readState(materialLayer.phase.status)}
          materialView={materialView}
          materialRow={locationMaterial}
          routes={locationRoutes}
          regionNames={regionNames}
          locationNames={locationNames}
          events={locationEvents}
          onOpenEvents={() => {
            onOpenEvents(placeFilterForLocation(location, displayName(location.name, location.id)));
          }}
          worldId={worldId}
          historyClient={effectiveHistoryClient}
        />
        <LocationAside
          location={location}
          region={regionOfLocation}
          routeCount={locationRoutes.length}
          eventCount={locationEvents === null ? null : locationEvents.length}
        />
      </div>
    </div>
  );
}

/** 某个地点上活着的 being（详情里用来算「本页」人数）。 */
function aliveBeingsByLocationRows(
  beings: readonly BeingRow[],
  locationId: string,
): readonly BeingRow[] {
  return beings.filter((being) => being.alive && being.location_id === locationId);
}
