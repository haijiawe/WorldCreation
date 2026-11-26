/**
 * 地图右侧的两种「看板」：区域级看选中地点，地点级看这一处的读数。
 *
 * 两个都是纯展示：不带自己的状态、不发请求、不知道 IPC 怎么调。谁选中了什么、
 * 数据从那层来，全由 `MapSection` 决定。
 */
import type { LocationRow, RegionRow } from '@worldcreation/contracts';

import { asLiteral, displayName } from './mapDrill';
import './map.css';

export interface RegionAsideProps {
  readonly region: RegionRow;
  readonly locations: readonly LocationRow[];
  /** 一端在区外、一端在区内的路线条数。 */
  readonly externalRouteCount: number;
  /** 当前选中的地点；`null` 表示还没点。 */
  readonly selected: LocationRow | null;
  /** 地点 id → 以它为端点的路线条数。 */
  readonly routeCountByLocation: ReadonlyMap<string, number>;
  readonly onDrillLocation: (locationId: string) => void;
}

/**
 * 区域级看板。
 *
 * 这一层刻意**不重复**列一遍地点清单：地点已经画在左边的圈上（名字、活人数、
 * 市场外圈都在节点上），再列一张表就是同一份数据两处渲染，两处还会各自跑偏。
 * 这里只展示「此刻点了哪一个」。
 */
export function RegionAside({
  region,
  locations,
  externalRouteCount,
  selected,
  routeCountByLocation,
  onDrillLocation,
}: RegionAsideProps) {
  const aliveTotal = locations.reduce(
    (total, location) => total + Number(location.alive_beings ?? 0),
    0,
  );

  return (
    <aside className="region-aside" data-testid="region-aside" aria-label="选中地点">
      <header className="region-aside__head">
        <p className="region-aside__coords" data-testid="region-aside-coords">
          区域 · 坐标 {region.x}, {region.y}
        </p>
        <h3 data-testid="region-aside-region">{displayName(region.name, region.id)}</h3>
        <p className="region-aside__summary" data-testid="region-aside-summary">
          地点 {asLiteral(locations.length)} · 活人 {asLiteral(aliveTotal)} · 区外路线{' '}
          {asLiteral(externalRouteCount)}
        </p>
      </header>

      {selected === null ? (
        <div className="region-aside__empty" data-testid="region-aside-empty">
          <p className="region-aside__empty-title">还没选地点</p>
          <p className="region-aside__empty-why">
            点圈上的节点看这一处的读数；双击节点（或选中后按「进入这一地点」）进到地点内部。
            节点可以用 Tab 聚焦、Enter 选中。
          </p>
        </div>
      ) : (
        <div className="region-aside__location" data-testid="region-aside-location">
          <h4 data-testid="region-aside-location-name">
            {displayName(selected.name, selected.id)}
          </h4>
          <p className="region-aside__id" data-testid="region-aside-location-id">
            {selected.id}
          </p>

          <dl className="region-aside__facts" data-testid="region-aside-location-facts">
            <div>
              <dt>活人</dt>
              <dd>{asLiteral(selected.alive_beings)}</dd>
            </div>
            <div>
              <dt>食物</dt>
              <dd>
                {asLiteral(selected.food_stock_g)} / {asLiteral(selected.food_capacity_g)} 克
              </dd>
            </div>
            <div>
              <dt>市场</dt>
              <dd>{selected.has_market ? '有' : '没有'}</dd>
            </div>
            <div>
              <dt>路线</dt>
              <dd>{asLiteral(routeCountByLocation.get(selected.id) ?? 0)} 条</dd>
            </div>
          </dl>

          <button
            type="button"
            className="button button--small"
            data-testid="region-aside-enter"
            onClick={() => {
              onDrillLocation(selected.id);
            }}
          >
            进入这一地点 ›
          </button>
        </div>
      )}
    </aside>
  );
}

export interface LocationAsideProps {
  readonly location: LocationRow;
  readonly region: RegionRow | null;
  readonly routeCount: number;
  /** 归属到这一地点的本页事件条数；`null` 表示事件读不出来。 */
  readonly eventCount: number | null;
}

/** 地点级看板：数字都在这里，列表在左边的主体里。 */
export function LocationAside({
  location,
  region,
  routeCount,
  eventCount,
}: LocationAsideProps) {
  const regionLabel =
    region === null ? location.region_name : displayName(region.name, region.id);

  return (
    <aside className="location-aside" data-testid="location-aside" aria-label="这一地点的读数">
      <header className="location-aside__head">
        <p className="location-aside__region" data-testid="location-aside-region">
          {regionLabel}
        </p>
        <h3 data-testid="location-aside-name">
          {displayName(location.name, location.id)}
        </h3>
        <p className="location-aside__id" data-testid="location-aside-id">
          {location.id}
        </p>
      </header>

      <dl className="location-aside__facts" data-testid="location-aside-facts">
        <div>
          <dt>活人</dt>
          <dd>{asLiteral(location.alive_beings)}</dd>
        </div>
        <div>
          <dt>食物库存 / 容量</dt>
          <dd>
            {asLiteral(location.food_stock_g)} / {asLiteral(location.food_capacity_g)} 克
          </dd>
        </div>
        <div>
          <dt>每 tick 回复</dt>
          <dd>{asLiteral(location.regen_per_tick_g)} 克</dd>
        </div>
        <div>
          <dt>座位</dt>
          <dd>{asLiteral(location.seats)}</dd>
        </div>
        <div>
          <dt>市场</dt>
          <dd>
            {location.has_market
              ? location.chartered_at === null
                ? '有（未经特许）'
                : `有（特许于 tick ${location.chartered_at}）`
              : '没有'}
          </dd>
        </div>
        <div>
          <dt>路线</dt>
          <dd>{asLiteral(routeCount)} 条</dd>
        </div>
        <div>
          <dt>本页事件</dt>
          <dd data-testid="location-aside-event-count">
            {eventCount === null ? '读不出来' : asLiteral(eventCount)}
          </dd>
        </div>
      </dl>
    </aside>
  );
}
