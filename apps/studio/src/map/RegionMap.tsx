/**
 * 区级图：把一个区域里的地点排成一圈，并把已探明的路线画成连线。
 *
 * ## 为什么不是「区域内部的地图」
 *
 * `Location` 在模型里没有坐标（只有所属 region），所以这一层画不出真实的空间关系。
 * 排成一圈是**明确声明过的**抽象：两地之间的距离不承载含义，连线只表示「这两地之间
 * 有一条已探明路线」。把地点画成方块栅格反而会被读成地址，那是模型给不了的东西。
 *
 * ## 区外路线只给计数
 *
 * 一端在这一区、另一端在区外的路线，在这里没有第二个端点可画。这里不把线画到画布
 * 边缘假装它「朝那边去了」，而是在节点上给一颗计数徽章，`title` 里写清对端是哪一区。
 *
 * ## 键盘
 *
 * 每个地点是可聚焦按钮：Tab 逐个走，Enter / 空格选中。双击直接进入这一地点（鼠标
 * 用户的捷径），键盘用户用选中后的「进入这一地点」按钮，两条路都通。
 */
import { useMemo } from 'react';
import type { KeyboardEvent as ReactKeyboardEvent } from 'react';

import type { LocationRow, RegionRow } from '@worldcreation/contracts';

import {
  MAP_NODE_RADIUS,
  asLiteral,
  displayName,
  groupRoutesByLocationPair,
  layoutRegionLocations,
  type DrawableRoute,
} from './mapDrill';
import './map.css';

export interface RegionMapProps {
  readonly region: RegionRow;
  /** 这一区的地点（由容器按 region 分好组）。 */
  readonly locations: readonly LocationRow[];
  /** 至少一端在这一区的路线。 */
  readonly routes: readonly DrawableRoute[];
  /** 区域 id → 名字，区外徽章的 title 用。 */
  readonly regionNames: ReadonlyMap<string, string>;
  readonly selectedLocationId: string | null;
  readonly onSelectLocation: (locationId: string) => void;
  /** 进入这一地点（双击与「进入这一地点」按钮都走这里）。 */
  readonly onDrillLocation: (locationId: string) => void;
}

export function RegionMap({
  region,
  locations,
  routes,
  regionNames,
  selectedLocationId,
  onSelectLocation,
  onDrillLocation,
}: RegionMapProps) {
  const layout = useMemo(() => layoutRegionLocations(locations), [locations]);

  /** 两端都在这一区的路线：只有在区级图上画得出线段的就是这些。 */
  const insideRoutes = useMemo(
    () =>
      routes.filter(
        (entry) => entry.fromRegion === region.id && entry.toRegion === region.id,
      ),
    [routes, region.id],
  );

  const pairs = useMemo(() => groupRoutesByLocationPair(insideRoutes), [insideRoutes]);

  /** 每个节点的区外路线条数 + 对端区名。 */
  const externalByLocation = useMemo(() => {
    const map = new Map<string, { count: number; regions: string[] }>();
    for (const entry of routes) {
      const outside = entry.fromRegion !== region.id || entry.toRegion !== region.id;
      if (!outside) {
        continue;
      }
      const localEnd =
        entry.fromRegion === region.id ? entry.fromLocation : entry.toLocation;
      const otherRegion =
        entry.fromRegion === region.id ? entry.toRegion : entry.fromRegion;
      const bucket = map.get(localEnd) ?? { count: 0, regions: [] };
      bucket.count += 1;
      const name = regionNames.get(otherRegion) ?? otherRegion.slice(0, 6);
      if (!bucket.regions.includes(name)) {
        bucket.regions.push(name);
      }
      map.set(localEnd, bucket);
    }
    return map;
  }, [routes, region.id, regionNames]);

  const nodePosition = useMemo(() => {
    const map = new Map<string, { x: number; y: number }>();
    for (const node of layout.nodes) {
      map.set(node.location.id, { x: node.x, y: node.y });
    }
    return map;
  }, [layout]);

  const handleNodeKeyDown = (
    event: ReactKeyboardEvent<SVGGElement>,
    locationId: string,
  ): void => {
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') {
      event.preventDefault();
      event.stopPropagation();
      onSelectLocation(locationId);
    }
  };

  return (
    <section className="region-map" data-testid="region-map" aria-label={`区域 ${displayName(region.name, region.id)} 的地点图`}>
      <p className="region-map__caveat" data-testid="region-map-caveat">
        地点在模型里<strong>没有坐标</strong>，所以这里按名字排成一圈——两地的远近不表示距离，
        连线只表示「这两地之间有一条已探明的路线」（来自探索层的 charted routes）。
      </p>

      {locations.length === 0 ? (
        <p className="region-map__empty" data-testid="region-map-empty">
          这一区还没有登记地点，所以没有可画的节点。
        </p>
      ) : (
        <div className="region-map__viewport" data-testid="region-map-viewport">
          <svg
            className="region-map__svg"
            data-testid="region-map-svg"
            viewBox={`0 0 ${layout.width} ${layout.height}`}
            role="group"
            aria-label="区域图：Tab 逐个走到地点，Enter 选中"
          >
            {/* 先画线，再画节点：节点压在线上，点击永远命中节点。 */}
            {pairs.map((pair) => {
              const from = nodePosition.get(pair.fromLocation);
              const to = nodePosition.get(pair.toLocation);
              if (from === undefined || to === undefined) {
                return null;
              }
              const dx = to.x - from.x;
              const dy = to.y - from.y;
              const length = Math.hypot(dx, dy);
              if (length === 0) {
                return null;
              }
              const unitX = dx / length;
              const unitY = dy / length;
              const gap = MAP_NODE_RADIUS + 2;
              return (
                <g
                  key={`${pair.fromLocation}|${pair.toLocation}`}
                  className="region-map__link"
                  data-testid={`region-map-link-${pair.fromLocation}-${pair.toLocation}`}
                  data-kinds={pair.kinds.join(',')}
                  data-best-safety={pair.bestSafety}
                >
                  <line
                    x1={from.x + unitX * gap}
                    y1={from.y + unitY * gap}
                    x2={to.x - unitX * gap}
                    y2={to.y - unitY * gap}
                    className={
                      pair.kinds.includes('voyage')
                        ? 'region-map__route region-map__route--voyage'
                        : 'region-map__route'
                    }
                  >
                    <title>
                      {`${pair.count} 条路线（${pair.kinds.join(' / ')}）· 最高安全 ${pair.bestSafety}`}
                    </title>
                  </line>
                  {pair.count > 1 ? (
                    <g>
                      <circle
                        className="region-map__link-badge"
                        cx={(from.x + to.x) / 2}
                        cy={(from.y + to.y) / 2}
                        r={9}
                      />
                      <text
                        className="region-map__link-count"
                        x={(from.x + to.x) / 2}
                        y={(from.y + to.y) / 2 + 3.5}
                        textAnchor="middle"
                      >
                        {pair.count}
                      </text>
                    </g>
                  ) : null}
                </g>
              );
            })}

            {layout.nodes.map((node) => {
              const location = node.location;
              const isSelected = location.id === selectedLocationId;
              const external = externalByLocation.get(location.id);
              return (
                <g
                  key={location.id}
                  className={
                    isSelected
                      ? 'region-map__node region-map__node--selected'
                      : 'region-map__node'
                  }
                  data-testid={`region-map-node-${location.id}`}
                  data-selected={isSelected ? 'true' : 'false'}
                  data-has-market={location.has_market ? 'true' : 'false'}
                  role="button"
                  tabIndex={0}
                  aria-pressed={isSelected}
                  aria-label={
                    `地点 ${displayName(location.name, location.id)}` +
                    `（活人 ${asLiteral(location.alive_beings)}；` +
                    `食物 ${asLiteral(location.food_stock_g)}/${asLiteral(location.food_capacity_g)} 克` +
                    `${location.has_market ? '；有市场' : ''}）`
                  }
                  onClick={() => {
                    onSelectLocation(location.id);
                  }}
                  onDoubleClick={() => {
                    onDrillLocation(location.id);
                  }}
                  onKeyDown={(event) => {
                    handleNodeKeyDown(event, location.id);
                  }}
                >
                  {location.has_market ? (
                    <circle
                      className="region-map__market-ring"
                      cx={node.x}
                      cy={node.y}
                      r={MAP_NODE_RADIUS + 5}
                    />
                  ) : null}
                  <circle className="region-map__disc" cx={node.x} cy={node.y} r={MAP_NODE_RADIUS} />
                  <text className="region-map__alive" x={node.x} y={node.y + 5} textAnchor="middle">
                    {asLiteral(location.alive_beings)}
                  </text>
                  <text
                    className="region-map__name"
                    data-testid={`region-map-name-${location.id}`}
                    x={node.x}
                    y={node.y + MAP_NODE_RADIUS + 18}
                    textAnchor="middle"
                  >
                    {displayName(location.name, location.id)}
                  </text>
                  {external !== undefined ? (
                    <g
                      className="region-map__external"
                      data-testid={`region-map-external-${location.id}`}
                    >
                      <circle cx={node.x + MAP_NODE_RADIUS - 4} cy={node.y - MAP_NODE_RADIUS + 4} r={10} />
                      <text
                        x={node.x + MAP_NODE_RADIUS - 4}
                        y={node.y - MAP_NODE_RADIUS + 8}
                        textAnchor="middle"
                      >
                        {external.count > 9 ? '9+' : external.count}
                      </text>
                      <title>{`区外路线 ${external.count} 条：${external.regions.join(' / ')}`}</title>
                    </g>
                  ) : null}
                </g>
              );
            })}
          </svg>
        </div>
      )}

      <div className="region-map__legend" data-testid="region-map-legend">
        <span className="region-map__legend-item">
          <span className="region-map__swatch region-map__swatch--solid" /> 条约路线
        </span>
        <span className="region-map__legend-item">
          <span className="region-map__swatch region-map__swatch--dashed" /> 航行路线
        </span>
        <span className="region-map__legend-item">
          <span className="region-map__nodemark" /> 圈里的数字＝活人
        </span>
        <span className="region-map__legend-item">
          <span className="region-map__ringmark" /> 外圈＝有市场
        </span>
        <span className="region-map__legend-note">
          双击节点进入地点；区外路线只在节点右上角计数，不画方向。
        </span>
      </div>
    </section>
  );
}
