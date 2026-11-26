/**
 * 世界地图：可缩放、可平移、可点选的栅格地图（纯 SVG，不引图形库）。
 *
 * ## 为什么是「窗口」而不是一张图
 *
 * 一个世界可能有几十个 region，一屏塞不下，塞下也读不出疏密。所以这里把地图
 * 当成一个**窗口**：视图（zoom/pan）是 UI 状态，地图内容是内容坐标，
 * 两者之间的换算全部在 `mapView.ts` 里，且带测试。窗口可以放大到看清单格，
 * 也可以缩到看全貌——同一份数据，两种读法。
 *
 * ## 地址是栅格坐标，不是经纬度
 *
 * region 的 `(x, y)` 是模型里的地址，原点左上。界面上写「坐标 3, 7」，
 * 不写「东经」「北纬」——模型里没有那两样东西，编一个出来是最容易被抄进
 * 设定集的那种谎。悬停读数给出光标所在格的地址；光标在留白或地图外时
 * 明确写「地图外」，不吸到最近的一格。
 *
 * ## 颜色只承载一件事：活人密度
 *
 * 格的深浅按「这一区活人数量相对全场最大值」分四档，图例写明。气候代码是
 * `u8` 编号、没有名字表，所以不参与着色（否则颜色会暗示一套并不存在的分类）。
 * 地点用圆点表示：实心＝没有市场，带环＝有市场（挂牌时间在详情里）。
 *
 * ## 键盘
 *
 * SVG 本身可聚焦：方向键平移、`+`/`-` 缩放、`0` 复位、`Esc` 取消选中。
 * 每个 region 也是可聚焦按钮（Enter/空格选中）。这比「只能拖鼠标」多一整套
 * 可用路径，而且拖拽与键盘改的是同一份 view 状态。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent } from 'react';

import type {
  LocationRow,
  RegionFlowRow,
  RegionMaterialRow,
  RegionRow,
} from '@worldcreation/contracts';

import type { RegionPairRoutes } from './mapDrill';
import {
  MAP_CELL,
  MAP_PAN_STEP,
  MAP_VIEW_INITIAL,
  MAP_ZOOM_STEP,
  cellCenter,
  cellOf,
  cellOrigin,
  contentExtent,
  panBy,
  screenToUser,
  zoomAt,
  type MapViewState,
} from './mapView';
import './map.css';

/** 数量字段的运行时类型：契约写 `bigint`，serde 发的是 number。 */
type WireInt = number | bigint;

/** 数字字面量：只用 `String()`，绝不跨类型算术。 */
function asLiteral(value: WireInt | null | undefined): string {
  if (typeof value === 'bigint') {
    return value.toString();
  }
  if (typeof value === 'number') {
    return Number.isFinite(value) ? String(value) : '未测量';
  }
  return '未测量';
}

/** 格子里的名字：超过 12 字才截，且保留尾部（序号通常在尾部）。 */
const LABEL_MAX = 12;

function cellLabel(name: string): string {
  const trimmed = name.trim();
  if (trimmed.length === 0) {
    return '无名字';
  }
  if (trimmed.length <= LABEL_MAX) {
    return trimmed;
  }
  return `${trimmed.slice(0, LABEL_MAX - 1)}…`;
}

/**
 * 活人密度的四档（0..4）。
 *
 * 分母取全场最大值而不是总和：一个区 2 个人、另一个区 200 个人时，按总和算
 * 前者会被压成 0 档，看着像无人区。按最大值分档，至少能读出「相对最密的有多密」。
 */
export function densityStep(alive: number, max: number): number {
  if (!Number.isFinite(alive) || alive <= 0) {
    return 0;
  }
  if (!Number.isFinite(max) || max <= 0) {
    return 0;
  }
  const ratio = alive / max;
  if (ratio >= 0.75) {
    return 4;
  }
  if (ratio >= 0.5) {
    return 3;
  }
  if (ratio >= 0.25) {
    return 2;
  }
  return 1;
}

export interface WorldMapProps {
  readonly regions: readonly RegionRow[];
  readonly locations: readonly LocationRow[];
  /** 栅格列数（契约给的值与实际坐标取大者由调用方算好）。 */
  readonly columns: number;
  readonly rows: number;
  readonly selectedRegionId: string | null;
  readonly onSelectRegion: (regionId: string) => void;
  /**
   * 每个 region 归到的事件条数。事件本身不带地点，这个计数由容器按
   * 「subject 所在地」推算后再交进来，地图只负责画标记。
   */
  readonly activityByRegion?: ReadonlyMap<string, number>;
  /**
   * 区域对之间的已探明路线（由容器按 `RouteRow.from/to` 落到两个 region 上算好）。
   *
   * 地图只画「哪两区之间有路、几条」；方向、安全、日期在区级图与详情里给。
   * 路线两端的 region 不在本页数据里时跳过那一条——宁可少画，也不猜它在哪。
   */
  readonly routePairs?: readonly RegionPairRoutes[];
  /**
   * 最近一次 census 里发生过的跨区流动（后端按 30 个 tick 的窗口折成区对）。
   *
   * 与路线是两件事：路线是「有路可走」，流动是「刚才真的有人走」。所以它
   * 画成带箭头的虚线，方向就是这条线的意思；两端的 region 不在本页时跳过。
   */
  readonly flowPairs?: readonly RegionFlowRow[];
  /**
   * 每个 region 的物质汇总（`world_state_view(material)` 的按区行）。
   *
   * 只在世界级地图上用：物质层的地点粒度只有计数，没有「哪个地点有什么种类」，
   * 所以这里按区画计数，不下钻到种类。
   */
  readonly materialByRegion?: ReadonlyMap<string, RegionMaterialRow>;
  /**
   * 物质层的读取状态。
   *
   * 与「读了但是空的」分开：读不出来时图例写「读不出来」，真为空时写「还没有
   * 物质实体」——把这两件事写成一句话会让读者以为世界是空的。
   */
  readonly materialState?: MaterialOverlayState;
}

/** 物质叠层的三种可显示状态（`idle` 表示这一级还用不到物质层）。 */
export type MaterialOverlayState = 'idle' | 'loading' | 'ready' | 'error';

/** 物质叠层上的六类计数：三样用图形（建筑/田块/矿脉），三样用字（地块/畜群/载具）。 */
type MaterialKey = 'parcels' | 'structures' | 'fields' | 'herds' | 'deposits' | 'vehicles';

interface MaterialMark {
  readonly key: MaterialKey;
  /** 字标（`label` 型）只用一个字，图例里写全称。 */
  readonly label: string;
  readonly glyph: 'label' | 'dot' | 'square' | 'triangle';
  readonly title: string;
}

const MATERIAL_MARKS: readonly MaterialMark[] = [
  { key: 'parcels', label: '地', glyph: 'label', title: '地块' },
  { key: 'structures', label: '建', glyph: 'dot', title: '建筑' },
  { key: 'fields', label: '田', glyph: 'square', title: '田块' },
  { key: 'herds', label: '畜', glyph: 'label', title: '畜群' },
  { key: 'deposits', label: '矿', glyph: 'triangle', title: '矿脉' },
  { key: 'vehicles', label: '车', glyph: 'label', title: '载具' },
];

/** 六类计数在 wire 上的字段名：叠层用短键，行类型用 `*_count`。 */
const MATERIAL_FIELDS: Readonly<Record<MaterialKey, keyof RegionMaterialRow>> = {
  parcels: 'parcel_count',
  structures: 'structure_count',
  fields: 'field_count',
  herds: 'herd_count',
  deposits: 'deposit_count',
  vehicles: 'vehicle_count',
};

/** 一行的某类计数：契约写数字，坏数据当 0，不把 NaN 画到图上。 */
function materialCount(row: RegionMaterialRow, key: MaterialKey): number {
  const value = row[MATERIAL_FIELDS[key]];
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

/** 这一区是否真的有任何物质实体：六类全 0 时不画标记，图例里说明是空。 */
export function materialHasAny(row: RegionMaterialRow): boolean {
  return MATERIAL_MARKS.some((mark) => materialCount(row, mark.key) > 0);
}

/** 悬停提示：把六类计数一次说全，读者不必对照图例去猜。 */
function materialTitle(row: RegionMaterialRow): string {
  return MATERIAL_MARKS.map((mark) => `${mark.title} ${asLiteral(materialCount(row, mark.key))}`).join(' · ');
}
/**
 * 流动线相对直线的横向偏移。
 *
 * 路线与流动常常落在同一对区域上，两条线完全重合就分不出哪条是哪条；
 * 往法线方向挪几个单位，两条都能看见。
 */
const FLOW_OFFSET = 7;

export function WorldMap({
  regions,
  locations,
  columns,
  rows,
  selectedRegionId,
  onSelectRegion,
  activityByRegion,
  routePairs,
  flowPairs,
  materialByRegion,
  materialState,
}: WorldMapProps) {
  const [view, setView] = useState<MapViewState>(MAP_VIEW_INITIAL);
  const [hover, setHover] = useState<{ x: number; y: number } | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const dragRef = useRef<{ pointerId: number; lastX: number; lastY: number } | null>(null);
  // 拖动过就不算点击：否则每次平移松手都会顺手选中一个 region。
  const draggedRef = useRef(false);

  const extent = contentExtent(columns, rows);

  /** 屏幕像素 → 内容坐标。jsdom 没有布局（宽度 0）时退回 scale = 1。 */
  const unitsPerPixel = useCallback((): number => {
    const node = svgRef.current;
    if (node === null) {
      return 1;
    }
    const rect = node.getBoundingClientRect();
    if (rect.width <= 0) {
      return 1;
    }
    return extent.width / rect.width;
  }, [extent.width]);

  const zoomByAtCenter = useCallback((factor: number) => {
    setView((current) =>
      zoomAt(current, factor, extent.width / 2, extent.height / 2),
    );
  }, [extent.width, extent.height]);

  const resetView = useCallback(() => {
    setView(MAP_VIEW_INITIAL);
  }, []);

  // 滚轮缩放：用原生监听而不是 React 的 onWheel，因为 React 在根节点上以
  // passive 方式订阅 wheel，那里调 preventDefault() 只会得到一条控制台警告，
  // 页面照旧滚动——地图就跟着页面一起跑了。
  useEffect(() => {
    const node = svgRef.current;
    if (node === null) {
      return undefined;
    }
    const onWheel = (event: WheelEvent): void => {
      event.preventDefault();
      const rect = node.getBoundingClientRect();
      if (rect.width <= 0) {
        zoomByAtCenter(event.deltaY < 0 ? MAP_ZOOM_STEP : 1 / MAP_ZOOM_STEP);
        return;
      }
      const scale = extent.width / rect.width;
      const anchorX = (event.clientX - rect.left) * scale;
      const anchorY = (event.clientY - rect.top) * scale;
      setView((current) =>
        zoomAt(current, event.deltaY < 0 ? MAP_ZOOM_STEP : 1 / MAP_ZOOM_STEP, anchorX, anchorY),
      );
    };
    node.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      node.removeEventListener('wheel', onWheel);
    };
  }, [extent.width, zoomByAtCenter]);

  const handleKeyDown = (event: ReactKeyboardEvent<SVGSVGElement>): void => {
    switch (event.key) {
      case 'ArrowLeft':
        setView((current) => panBy(current, -MAP_PAN_STEP, 0));
        break;
      case 'ArrowRight':
        setView((current) => panBy(current, MAP_PAN_STEP, 0));
        break;
      case 'ArrowUp':
        setView((current) => panBy(current, 0, -MAP_PAN_STEP));
        break;
      case 'ArrowDown':
        setView((current) => panBy(current, 0, MAP_PAN_STEP));
        break;
      case '+':
      case '=':
        zoomByAtCenter(MAP_ZOOM_STEP);
        break;
      case '-':
      case '_':
        zoomByAtCenter(1 / MAP_ZOOM_STEP);
        break;
      case '0':
        resetView();
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const handlePointerDown = (event: ReactPointerEvent<SVGSVGElement>): void => {
    dragRef.current = { pointerId: event.pointerId, lastX: event.clientX, lastY: event.clientY };
    draggedRef.current = false;
    const target = event.currentTarget;
    if (typeof target.setPointerCapture === 'function') {
      try {
        target.setPointerCapture(event.pointerId);
      } catch {
        // 捕获失败不影响拖动本身：只是离开视口后会丢事件。
      }
    }
  };

  const handlePointerMove = (event: ReactPointerEvent<SVGSVGElement>): void => {
    const node = svgRef.current;
    if (node !== null) {
      const rect = node.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        const scale = extent.width / rect.width;
        const point = screenToUser(event.clientX - rect.left, event.clientY - rect.top, view, scale);
        setHover(cellOf(point.ux, point.uy, columns, rows));
      }
    }
    const drag = dragRef.current;
    if (drag === null) {
      return;
    }
    const dx = event.clientX - drag.lastX;
    const dy = event.clientY - drag.lastY;
    drag.lastX = event.clientX;
    drag.lastY = event.clientY;
    if (dx === 0 && dy === 0) {
      return;
    }
    if (Math.abs(dx) + Math.abs(dy) > 2) {
      draggedRef.current = true;
    }
    const scale = unitsPerPixel();
    setView((current) => panBy(current, (dx * scale) / current.zoom, (dy * scale) / current.zoom));
  };

  const endDrag = (event: ReactPointerEvent<SVGSVGElement>): void => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (drag === null) {
      return;
    }
    const target = event.currentTarget;
    if (typeof target.releasePointerCapture === 'function') {
      try {
        target.releasePointerCapture(drag.pointerId);
      } catch {
        // 已经释放过就忽略。
      }
    }
  };

  /** 同一格可能有多个 region（契约允许）：按 (x, y) 分桶。 */
  const byCell = useMemo(() => {
    const map = new Map<string, RegionRow[]>();
    for (const region of regions) {
      const key = `${region.x},${region.y}`;
      const bucket = map.get(key);
      if (bucket === undefined) {
        map.set(key, [region]);
      } else {
        bucket.push(region);
      }
    }
    return map;
  }, [regions]);

  const locationsByRegion = useMemo(() => {
    const map = new Map<string, LocationRow[]>();
    for (const location of locations) {
      const bucket = map.get(location.region);
      if (bucket === undefined) {
        map.set(location.region, [location]);
      } else {
        bucket.push(location);
      }
    }
    return map;
  }, [locations]);

  const maxAlive = useMemo(
    () => regions.reduce((max, region) => Math.max(max, region.alive_beings), 0),
    [regions],
  );


  /**
   * 物质叠层里任何一个区有实体吗。
   *
   * 只用来决定图例写「还没有物质实体」还是照常列形状：图本身不需要这个值，
   * 每个区自己知道要不要画。
   */
  const materialAnywhere = useMemo(() => {
    if (materialByRegion === undefined) {
      return false;
    }
    for (const row of materialByRegion.values()) {
      if (materialHasAny(row)) {
        return true;
      }
    }
    return false;
  }, [materialByRegion]);
  /** 区域 id → 栅格坐标，路线叠线要用。 */
  const regionCell = useMemo(() => {
    const map = new Map<string, { x: number; y: number }>();
    for (const region of regions) {
      map.set(region.id, { x: region.x, y: region.y });
    }
    return map;
  }, [regions]);

  /**
   * 路线叠线：两端区域都在本页时才画。两端重合（同区）没有意义，跳过。
   * 端点各让开 26 个单位，免得线头戳进格子里压住名字。
   */
  const routeLines = useMemo(() => {
    if (routePairs === undefined) {
      return [];
    }
    const rows: {
      key: string;
      fromRegion: string;
      toRegion: string;
      x1: number;
      y1: number;
      x2: number;
      y2: number;
      midX: number;
      midY: number;
      count: number;
      kinds: readonly string[];
      bestSafety: number;
    }[] = [];
    for (const pair of routePairs) {
      const from = regionCell.get(pair.fromRegion);
      const to = regionCell.get(pair.toRegion);
      if (from === undefined || to === undefined) {
        continue;
      }
      if (from.x === to.x && from.y === to.y) {
        continue;
      }
      const start = cellCenter(from.x, from.y);
      const end = cellCenter(to.x, to.y);
      const dx = end.cx - start.cx;
      const dy = end.cy - start.cy;
      const length = Math.hypot(dx, dy);
      if (length === 0) {
        continue;
      }
      const unitX = dx / length;
      const unitY = dy / length;
      const gap = 26;
      rows.push({
        key: `${pair.fromRegion}|${pair.toRegion}`,
        fromRegion: pair.fromRegion,
        toRegion: pair.toRegion,
        x1: start.cx + unitX * gap,
        y1: start.cy + unitY * gap,
        x2: end.cx - unitX * gap,
        y2: end.cy - unitY * gap,
        midX: (start.cx + end.cx) / 2,
        midY: (start.cy + end.cy) / 2,
        count: pair.count,
        kinds: pair.kinds,
        bestSafety: pair.bestSafety,
      });
    }
    return rows;
  }, [routePairs, regionCell]);

  /**
   * 流动叠线：带箭头的虚线，端点比路线再往里收一点，箭头占掉尾段。
   *
   * 箭头画成三角形而不是 SVG marker：这份图没有 defs，marker 的 id 还要
   * 防重复，多边形只多两行，还省掉一层引用。
   */
  const flowLines = useMemo(() => {
    if (flowPairs === undefined) {
      return [];
    }
    const rows: {
      key: string;
      fromRegion: string;
      toRegion: string;
      x1: number;
      y1: number;
      x2: number;
      y2: number;
      arrow: string;
      midX: number;
      midY: number;
      count: number;
    }[] = [];
    for (const pair of flowPairs) {
      if (pair.count <= 0) {
        continue;
      }
      const from = regionCell.get(pair.from_region);
      const to = regionCell.get(pair.to_region);
      if (from === undefined || to === undefined) {
        continue;
      }
      if (from.x === to.x && from.y === to.y) {
        continue;
      }
      const start = cellCenter(from.x, from.y);
      const end = cellCenter(to.x, to.y);
      const dx = end.cx - start.cx;
      const dy = end.cy - start.cy;
      const length = Math.hypot(dx, dy);
      if (length === 0) {
        continue;
      }
      const unitX = dx / length;
      const unitY = dy / length;
      const sideX = -unitY * FLOW_OFFSET;
      const sideY = unitX * FLOW_OFFSET;
      const gap = 30;
      const tipX = end.cx - unitX * gap + sideX;
      const tipY = end.cy - unitY * gap + sideY;
      const backX = tipX - unitX * 9;
      const backY = tipY - unitY * 9;
      rows.push({
        key: `flow|${pair.from_region}|${pair.to_region}`,
        fromRegion: pair.from_region,
        toRegion: pair.to_region,
        x1: start.cx + unitX * gap + sideX,
        y1: start.cy + unitY * gap + sideY,
        x2: backX,
        y2: backY,
        arrow: [
          `${tipX},${tipY}`,
          `${backX - unitY * 4.5},${backY + unitX * 4.5}`,
          `${backX + unitY * 4.5},${backY - unitX * 4.5}`,
        ].join(' '),
        midX: (start.cx + end.cx) / 2 + sideX,
        midY: (start.cy + end.cy) / 2 + sideY,
        count: pair.count,
      });
    }
    return rows;
  }, [flowPairs, regionCell]);

  const selected = regions.find((region) => region.id === selectedRegionId) ?? null;

  return (
    <section className="map" data-testid="world-map" aria-label="世界地图">
      <div className="map__toolbar" data-testid="world-map-toolbar">
        <span className="map__zoom" data-testid="world-map-zoom">
          ×{view.zoom.toFixed(2)}
        </span>
        <button
          type="button"
          className="button button--small"
          data-testid="world-map-zoom-in"
          onClick={() => {
            zoomByAtCenter(MAP_ZOOM_STEP);
          }}
        >
          放大
        </button>
        <button
          type="button"
          className="button button--small"
          data-testid="world-map-zoom-out"
          onClick={() => {
            zoomByAtCenter(1 / MAP_ZOOM_STEP);
          }}
        >
          缩小
        </button>
        <button
          type="button"
          className="button button--small"
          data-testid="world-map-reset"
          onClick={resetView}
        >
          复位
        </button>
        <span className="map__readout" data-testid="world-map-readout" aria-live="off">
          {hover === null
            ? '地图外'
            : (() => {
                const bucket = byCell.get(`${hover.x},${hover.y}`) ?? [];
                const names = bucket.map((region) => region.name.trim() || region.id.slice(0, 6));
                const where = names.length === 0 ? '无区域' : names.join(' / ');
                return `坐标 ${hover.x}, ${hover.y} · ${where}`;
              })()}
        </span>
      </div>

      <div className="map__viewport" data-testid="world-map-viewport">
        <svg
          ref={svgRef}
          className="map__svg"
          data-testid="world-map-svg"
          viewBox={`0 0 ${extent.width} ${extent.height}`}
          role="group"
          aria-label="世界地图画布：方向键平移，加减号缩放，0 复位"
          tabIndex={0}
          onKeyDown={handleKeyDown}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
          onPointerLeave={(event) => {
            setHover(null);
            endDrag(event);
          }}
        >
          <g transform={`translate(${view.panX} ${view.panY}) scale(${view.zoom})`}>
            {/*
             * 空格也画：没有区域的格子不是「缺数据」，是这个世界确实没有那一片。
             * 画成虚线让两种空区分开——「读不出来」在容器层，不在这里。
             */}
            {Array.from({ length: rows }, (_, y) =>
              Array.from({ length: columns }, (_, x) => {
                const { left, top } = cellOrigin(x, y);
                return (
                  <rect
                    key={`empty-${x}-${y}`}
                    className={
                      byCell.has(`${x},${y}`) ? 'map__empty map__empty--faded' : 'map__empty'
                    }
                    x={left}
                    y={top}
                    width={MAP_CELL}
                    height={MAP_CELL}
                    rx={10}
                  />
                );
              }),
            )}


            {regions.map((region) => {
              const { left, top } = cellOrigin(region.x, region.y);
              const { cx, cy } = cellCenter(region.x, region.y);
              const isSelected = region.id === selectedRegionId;
              const step = densityStep(region.alive_beings, maxAlive);
              const spots = locationsByRegion.get(region.id) ?? [];
              const activity = activityByRegion?.get(region.id) ?? 0;
              const material = materialByRegion?.get(region.id);
              return (
                <g
                  key={region.id}
                  className={isSelected ? 'map__region map__region--selected' : 'map__region'}
                  data-testid={`world-map-region-${region.id}`}
                  data-selected={isSelected ? 'true' : 'false'}
                  data-density={`${step}`}
                  data-x={region.x}
                  data-y={region.y}
                  role="button"
                  tabIndex={0}
                  aria-pressed={isSelected}
                  aria-label={
                    `区域 ${region.name.trim() || region.id.slice(0, 6)}` +
                    `（坐标 ${region.x}, ${region.y}；活人 ${asLiteral(region.alive_beings)}；` +
                    `地点 ${asLiteral(region.location_count)}）`
                  }
                  onClick={() => {
                    if (draggedRef.current) {
                      return;
                    }
                    onSelectRegion(region.id);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') {
                      event.preventDefault();
                      event.stopPropagation();
                      onSelectRegion(region.id);
                    }
                  }}
                >
                  <rect
                    className={`map__cell map__cell--density-${step}`}
                    x={left}
                    y={top}
                    width={MAP_CELL}
                    height={MAP_CELL}
                    rx={10}
                  />
                  <text
                    className="map__name"
                    data-testid={`world-map-region-name-${region.id}`}
                    x={left + 10}
                    y={top + 22}
                  >
                    {cellLabel(region.name)}
                  </text>
                  <text className="map__coords" x={left + 10} y={top + 38}>
                    {region.x}, {region.y}
                  </text>
                  <text className="map__count" x={left + 10} y={top + MAP_CELL - 12}>
                    活人 {asLiteral(region.alive_beings)} · 地点 {asLiteral(region.location_count)}
                  </text>

                  {/*
                   * 物质叠层：六类计数，三样用图形（实心点＝建筑、小方块＝田块、
                   * 三角＝矿脉），三样用字（地＝地块、畜＝畜群、车＝载具）。
                   * 六类全 0 时不画——画六个 0 会让「没有实体」和「读不出来」难分。
                   */}
                  {material !== undefined && materialHasAny(material) ? (
                    <g
                      className="map__material"
                      data-testid={`world-map-material-${region.id}`}
                    >
                      <title>{materialTitle(material)}</title>
                      {MATERIAL_MARKS.map((mark, index) => {
                        const column = index % 3;
                        const row = Math.floor(index / 3);
                        const x = left + 16 + column * 36;
                        const y = top + 96 + row * 14;
                        const count = materialCount(material, mark.key);
                        return (
                          <g
                            key={mark.key}
                            className="map__material-item"
                            data-kind={mark.key}
                            data-count={count}
                          >
                            {mark.glyph === 'dot' ? (
                              <circle className="map__material-dot" cx={x + 3} cy={y - 3} r={3} />
                            ) : null}
                            {mark.glyph === 'square' ? (
                              <rect
                                className="map__material-square"
                                x={x}
                                y={y - 6}
                                width={6}
                                height={6}
                                rx={1}
                              />
                            ) : null}
                            {mark.glyph === 'triangle' ? (
                              <polygon
                                className="map__material-triangle"
                                points={`${x},${y} ${x + 3},${y - 6} ${x + 6},${y}`}
                              />
                            ) : null}
                            {mark.glyph === 'label' ? (
                              <text className="map__material-count" x={x} y={y}>
                                {mark.label}
                              </text>
                            ) : null}
                            <text
                              className="map__material-count"
                              data-testid={`world-map-material-${region.id}-${mark.key}`}
                              x={mark.glyph === 'label' ? x + 10 : x + 9}
                              y={y}
                            >
                              {asLiteral(count)}
                            </text>
                          </g>
                        );
                      })}
                    </g>
                  ) : null}

                  {/* 地点圆点：有市场带环。位置按序号铺成小圆环，避免叠在一起。 */}
                  <g data-testid={`world-map-spots-${region.id}`}>
                    {spots.slice(0, 9).map((spot, index) => {
                      const total = Math.min(spots.length, 9);
                      const angle = (2 * Math.PI * index) / Math.max(1, total) - Math.PI / 2;
                      const radius = MAP_CELL * 0.24;
                      const sx = cx + Math.cos(angle) * radius;
                      const sy = cy + Math.sin(angle) * radius - 4;
                      return (
                        <circle
                          key={spot.id}
                          className={
                            spot.has_market ? 'map__spot map__spot--market' : 'map__spot'
                          }
                          data-testid={`world-map-spot-${spot.id}`}
                          data-has-market={spot.has_market ? 'true' : 'false'}
                          cx={sx}
                          cy={sy}
                          r={spot.has_market ? 4.6 : 3.2}
                        >
                          <title>
                            {`${spot.name.trim() || spot.id.slice(0, 6)} · 活人 ${asLiteral(spot.alive_beings)}` +
                              ` · 食物 ${asLiteral(spot.food_stock_g)}/${asLiteral(spot.food_capacity_g)} 克` +
                              (spot.has_market ? ' · 有市场' : '')}
                          </title>
                        </circle>
                      );
                    })}
                    {spots.length > 9 ? (
                      <text className="map__spot-more" x={left + MAP_CELL - 12} y={top + MAP_CELL - 12} textAnchor="end">
                        +{spots.length - 9}
                      </text>
                    ) : null}
                  </g>

                  {/* 事件标记：只给有归属事件的格子点一颗，条数写在圆里。 */}
                  {activity > 0 ? (
                    <g className="map__activity" data-testid={`world-map-activity-${region.id}`}>
                      <circle cx={left + MAP_CELL - 18} cy={top + 20} r={10} />
                      <text x={left + MAP_CELL - 18} y={top + 24} textAnchor="middle">
                        {activity > 9 ? '9+' : activity}
                      </text>
                    </g>
                  ) : null}
                </g>
              );
            })}

            {/*
             * 路线画在区域之后：区域格子是不透明底，画在它下面等于整条线都被盖掉——
             * 这条线是「两区之间已探明」的唯一画面证据，必须看得见。整组不吃指针事件。
             */}
            {routeLines.length > 0 ? (
              <g className="map__routes" data-testid="world-map-routes">
                {routeLines.map((line) => (
                  <g
                    key={line.key}
                    className="map__route"
                    data-testid={`world-map-route-${line.fromRegion}-${line.toRegion}`}
                    data-count={line.count}
                    data-best-safety={line.bestSafety}
                  >
                    <line
                      className={
                        line.kinds.every((kind) => kind === 'voyage')
                          ? 'map__route-line map__route-line--voyage'
                          : 'map__route-line'
                      }
                      x1={line.x1}
                      y1={line.y1}
                      x2={line.x2}
                      y2={line.y2}
                    >
                      <title>
                        {`${line.count} 条路线（${line.kinds.join(' / ')}）· 最高安全 ${line.bestSafety}/5`}
                      </title>
                    </line>
                    {line.count > 1 ? (
                      <>
                        <circle
                          className="map__route-badge"
                          cx={line.midX}
                          cy={line.midY}
                          r={9}
                        />
                        <text
                          className="map__route-count"
                          x={line.midX}
                          y={line.midY + 3.5}
                          textAnchor="middle"
                        >
                          {line.count}
                        </text>
                      </>
                    ) : null}
                  </g>
                ))}
              </g>
            ) : null}

            {/* 流动画在路线之上：它是「刚才真的有人走」这一层最新的信息。 */}
            {flowLines.length > 0 ? (
              <g className="map__flows" data-testid="world-map-flows">
                {flowLines.map((line) => (
                  <g
                    key={line.key}
                    className="map__flow"
                    data-testid={`world-map-flow-${line.fromRegion}-${line.toRegion}`}
                    data-count={line.count}
                  >
                    <line
                      className="map__flow-line"
                      x1={line.x1}
                      y1={line.y1}
                      x2={line.x2}
                      y2={line.y2}
                    >
                      <title>{`最近 30 tick 里有 ${line.count} 人从这一区走到那一区`}</title>
                    </line>
                    <polygon className="map__flow-arrow" points={line.arrow} />
                    {line.count > 1 ? (
                      <>
                        <circle
                          className="map__flow-badge"
                          cx={line.midX}
                          cy={line.midY}
                          r={9}
                        />
                        <text
                          className="map__flow-count"
                          x={line.midX}
                          y={line.midY + 3.5}
                          textAnchor="middle"
                        >
                          {line.count > 99 ? '99+' : line.count}
                        </text>
                      </>
                    ) : null}
                  </g>
                ))}
              </g>
            ) : null}
          </g>
        </svg>
      </div>

      <div className="map__legend" data-testid="world-map-legend">
        <span className="map__legend-item">
          <span className="map__swatch map__swatch--density-1" /> 活人少
        </span>
        <span className="map__legend-item">
          <span className="map__swatch map__swatch--density-4" /> 活人多
        </span>
        <span className="map__legend-item">
          <span className="map__dot" /> 地点
        </span>
        <span className="map__legend-item">
          <span className="map__dot map__dot--market" /> 有市场
        </span>
        <span className="map__legend-item">
          <span className="map__badge">3</span> 归属事件条数
        </span>
        {materialState === 'ready' ? (
          <span className="map__legend-item" data-testid="world-map-legend-material">
            {'● 建筑 · ■ 田块 · ▲ 矿脉；地／畜／车 是地块、畜群、载具的计数'}
          </span>
        ) : null}
        {routeLines.length > 0 ? (
          <span className="map__legend-item" data-testid="world-map-legend-routes">
            <span className="map__swatch map__swatch--route" /> 已探明路线
          </span>
        ) : null}
        {flowLines.length > 0 ? (
          <span className="map__legend-item" data-testid="world-map-legend-flows">
            <span className="map__swatch map__swatch--flow" /> 最近的流动
          </span>
        ) : null}
        <span className="map__legend-note">
          深浅只表示活人相对密度；气候是编号、没有名字表，所以不参与着色。
          {materialState === 'loading' ? '物质层正在读，读完才画格子上的物质标记。' : ''}
          {materialState === 'error' ? '物质层读不出来，所以这一遍格子上的物质标记缺席——' + '这是缺数据，不是没有实体。' : ''}
          {materialState === 'ready' && !materialAnywhere
            ? '物质层读到了，但这个世界还没有任何物质实体：六类计数全是 0，所以格子上不画标记。'
            : ''}
          {routeLines.length > 0
            ? '线上的数字是这两区之间的路线条数，方向与安全在区级图里看。'
            : ''}
          {flowLines.length > 0
            ? '带箭头的虚线是最近 30 个 tick 里真的走动过的人，箭头指去向，数字是人数。'
            : ''}
        </span>
      </div>

      {selected !== null ? (
        <p className="map__hint" data-testid="world-map-selected-hint">
          已选 {selected.name.trim() || selected.id.slice(0, 6)}（坐标 {selected.x}, {selected.y}）：
          详情与事件在右侧。
        </p>
      ) : null}
    </section>
  );
}
