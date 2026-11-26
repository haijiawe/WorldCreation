/**
 * 地图下钻的纯函数层：世界 → 区域 → 地点。
 *
 * ## 为什么只有三级
 *
 * 模型里真实存在的层级只有三级：region（带栅格坐标）、location（属于某个 region，
 * **没有自己的坐标**）、以及挂在 location 上的 being / 市场 / 作坊 / 建筑。再往下
 * （「房子里面」）模型里没有实体——being 只挂在 location 上，不挂在建筑上。
 *
 * 上一级是「国家边界」这件事也做不到：`Polity` 只有国库，`Faction` 只有名字与
 * 力量，全 state 没有任何 region → polity 的归属表。所以下钻的第二级是**区域**，
 * 不是国界；界面上不许把它画成国界。
 *
 * ## 路线是地点到地点
 *
 * `RouteRow.from/to` 是 **location** 的 base32 id（`world-sim` 的 frontier 事实
 * 就是这么写的），所以一条路线能落到两个 region 上——这是世界级叠线唯一的依据。
 * 端点在该地理层里查不到时（历史被裁掉、或契约外来源）不猜，计入 `unknownEnds`。
 *
 * ## 纯函数
 *
 * 这里不碰 React、不读全局；所有顺序都由数据本身决定（名字、id），所以同一份输入
 * 永远画出同一张图。
 */
import type { LocationRow, RegionRow, RouteRow } from '@worldcreation/contracts';

/** 当前下钻到哪一级。 */
export type MapLevel =
  | { readonly kind: 'world' }
  | { readonly kind: 'region'; readonly regionId: string }
  | { readonly kind: 'location'; readonly regionId: string; readonly locationId: string };

/** 世界级（默认）。常量而非字面量，避免每渲染换引用。 */
export const MAP_LEVEL_WORLD: MapLevel = { kind: 'world' };

/** 面包屑的一段。 */
export interface MapCrumb {
  readonly level: MapLevel;
  readonly label: string;
}

/** 名字的展示回落：没有名字就用 id 前 6 位，与地图格子里的写法一致。 */
export function displayName(name: string, id: string): string {
  const trimmed = name.trim();
  return trimmed.length === 0 ? id.slice(0, 6) : trimmed;
}

/**
 * 面包屑：世界 › 区域 › 地点。
 *
 * 只给得出证据的层级：区域现在不在清单里就不画（下钻状态可能指向一次重新读取
 * 之后已经消失的 region），这样面包屑不会指着一个不存在的节点。
 */
export function levelTrail(
  level: MapLevel,
  regions: readonly RegionRow[],
  locations: readonly LocationRow[],
): readonly MapCrumb[] {
  if (level.kind === 'world') {
    return [{ level: MAP_LEVEL_WORLD, label: '世界' }];
  }
  const region = regions.find((row) => row.id === level.regionId);
  const trail: MapCrumb[] = [{ level: MAP_LEVEL_WORLD, label: '世界' }];
  if (region === undefined) {
    return trail;
  }
  trail.push({
    level: { kind: 'region', regionId: region.id },
    label: displayName(region.name, region.id),
  });
  if (level.kind === 'location') {
    const location = locations.find((row) => row.id === level.locationId);
    if (location !== undefined) {
      trail.push({
        level: { kind: 'location', regionId: region.id, locationId: location.id },
        label: displayName(location.name, location.id),
      });
    }
  }
  return trail;
}

/** 进入一个区域。 */
export function drillToRegion(regionId: string): MapLevel {
  return { kind: 'region', regionId };
}

/** 进入一个地点（必须带着它所属的区域，否则返回不到正确的一层）。 */
export function drillToLocation(regionId: string, locationId: string): MapLevel {
  return { kind: 'location', regionId, locationId };
}

/** 回到上一级：地点 → 区域 → 世界。 */
export function levelUp(level: MapLevel): MapLevel {
  if (level.kind === 'location') {
    return { kind: 'region', regionId: level.regionId };
  }
  return MAP_LEVEL_WORLD;
}

/** 已落到两级坐标上的一条路线。 */
export interface DrawableRoute {
  readonly route: RouteRow;
  readonly fromLocation: string;
  readonly toLocation: string;
  readonly fromRegion: string;
  readonly toRegion: string;
}

/** 路线索引：能画的、端点查不到的、以及起终同点的（理论上不该出现）。 */
export interface RouteIndex {
  readonly drawable: readonly DrawableRoute[];
  /** 端点不在当前地理层里的路线条数：不猜它在哪，只报数。 */
  readonly unknownEnds: number;
  /** `from === to` 的路线条数：画不出线段，单独计数而不是画一个点。 */
  readonly selfJoins: number;
}

/**
 * 把路线落到区域上。
 *
 * `locations` 必须来自**同一份**地理层——跨层混用 id 会把路线画到别处去。
 */
export function indexRoutes(
  routes: readonly RouteRow[],
  locations: readonly LocationRow[],
): RouteIndex {
  const regionOf = new Map<string, string>();
  for (const location of locations) {
    regionOf.set(location.id.trim(), location.region);
  }
  const drawable: DrawableRoute[] = [];
  let unknownEnds = 0;
  let selfJoins = 0;
  for (const route of routes) {
    const from = route.from.trim();
    const to = route.to.trim();
    if (from === to) {
      selfJoins += 1;
      continue;
    }
    const fromRegion = regionOf.get(from);
    const toRegion = regionOf.get(to);
    if (fromRegion === undefined || toRegion === undefined) {
      unknownEnds += 1;
      continue;
    }
    drawable.push({ route, fromLocation: from, toLocation: to, fromRegion, toRegion });
  }
  return { drawable, unknownEnds, selfJoins };
}

/** 一端落在这一区里的路线（区级视图用）。 */
export function routesOfRegion(index: RouteIndex, regionId: string): readonly DrawableRoute[] {
  return index.drawable.filter(
    (entry) => entry.fromRegion === regionId || entry.toRegion === regionId,
  );
}

/** 一端落在这个地点上的路线（地点内部用）。 */
export function routesOfLocation(
  index: RouteIndex,
  locationId: string,
): readonly DrawableRoute[] {
  return index.drawable.filter(
    (entry) => entry.fromLocation === locationId || entry.toLocation === locationId,
  );
}

/** 两个区域之间的路线汇总（世界级叠线用：多条并成一条，标条数）。 */
export interface RegionPairRoutes {
  readonly fromRegion: string;
  readonly toRegion: string;
  readonly count: number;
  readonly kinds: readonly string[];
  /** 这批路线里最高的安全等级，`0..=5`。 */
  readonly bestSafety: number;
}

/**
 * 按区域对汇总路线。
 *
 * 一对区域的先后按 id 排：`A→B` 与 `B→A` 是同一对，合成一条，否则同一段海上
 * 会画出两条方向相反、位置几乎重合的线。
 */
export function groupRoutesByRegionPair(
  routes: readonly DrawableRoute[],
): readonly RegionPairRoutes[] {
  const buckets = new Map<string, { fromRegion: string; toRegion: string; count: number; kinds: Set<string>; bestSafety: number }>();
  for (const entry of routes) {
    const [a, b] =
      entry.fromRegion <= entry.toRegion
        ? [entry.fromRegion, entry.toRegion]
        : [entry.toRegion, entry.fromRegion];
    const key = `${a}|${b}`;
    const bucket = buckets.get(key);
    if (bucket === undefined) {
      buckets.set(key, {
        fromRegion: a,
        toRegion: b,
        count: 1,
        kinds: new Set([entry.route.kind]),
        bestSafety: entry.route.safety,
      });
      continue;
    }
    bucket.count += 1;
    bucket.kinds.add(entry.route.kind);
    bucket.bestSafety = Math.max(bucket.bestSafety, entry.route.safety);
  }
  return [...buckets.values()]
    .map((bucket) => ({
      fromRegion: bucket.fromRegion,
      toRegion: bucket.toRegion,
      count: bucket.count,
      kinds: [...bucket.kinds].sort(),
      bestSafety: bucket.bestSafety,
    }))
    .sort((left, right) => {
      if (left.fromRegion !== right.fromRegion) {
        return left.fromRegion < right.fromRegion ? -1 : 1;
      }
      if (left.toRegion !== right.toRegion) {
        return left.toRegion < right.toRegion ? -1 : 1;
      }
      return 0;
    });
}

/** 区级图里的一个地点节点。 */
export interface LocationNode {
  readonly location: LocationRow;
  readonly x: number;
  readonly y: number;
}

/** 区级图的几何：节点位置加画布尺寸。 */
export interface RegionLayout {
  readonly nodes: readonly LocationNode[];
  readonly width: number;
  readonly height: number;
  readonly centerX: number;
  readonly centerY: number;
  readonly radius: number;
}

/** 节点半径（像素，SVG 用户单位）。 */
export const MAP_NODE_RADIUS = 26;
/** 画布四周留白：够放名字的长度。 */
export const MAP_NODE_PAD = 72;

function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

/**
 * 区级图布局：地点按名字排成一圈。
 *
 * 为什么是圆：`Location` 在模型里**没有坐标**，画成栅格会暗示一套不存在的地址。
 * 排成一圈时任意两地之间的距离都不承载含义，连线只表示「这两地之间有一条已探明
 * 路线」，这是数据支持的读法。顺序按（名字, id）定，所以每次读图都是同一张。
 */
export function layoutRegionLocations(locations: readonly LocationRow[]): RegionLayout {
  const sorted = [...locations].sort((left, right) => {
    const leftName = displayName(left.name, left.id);
    const rightName = displayName(right.name, right.id);
    if (leftName !== rightName) {
      return leftName < rightName ? -1 : 1;
    }
    if (left.id === right.id) {
      return 0;
    }
    return left.id < right.id ? -1 : 1;
  });
  const count = sorted.length;
  const radius = count <= 1 ? 0 : Math.max(130, count * 34);
  const centerX = round2(radius + MAP_NODE_PAD);
  const centerY = round2(radius + MAP_NODE_PAD);
  const width = round2(2 * (radius + MAP_NODE_PAD));
  const height = width;
  const nodes: LocationNode[] = sorted.map((location, index) => {
    if (count <= 1) {
      return { location, x: centerX, y: centerY };
    }
    const angle = (2 * Math.PI * index) / count - Math.PI / 2;
    return {
      location,
      x: round2(centerX + Math.cos(angle) * radius),
      y: round2(centerY + Math.sin(angle) * radius),
    };
  });
  return { nodes, width, height, centerX, centerY, radius };
}

/** 两个地点之间的路线汇总（区级图用：同一对地点只画一条线，标条数）。 */
export interface LocationPairRoutes {
  readonly fromLocation: string;
  readonly toLocation: string;
  readonly count: number;
  readonly kinds: readonly string[];
  /** 这批路线里最高的安全等级，`0..=5`。 */
  readonly bestSafety: number;
}

/**
 * 按地点对汇总路线。
 *
 * 一对地点只留一条线段：同两地之间可能既有条约又有航行，也可能是往返两条记录，
 * 全画出来就是一堆重合的线，读不出「有几条路」。
 */
export function groupRoutesByLocationPair(
  routes: readonly DrawableRoute[],
): readonly LocationPairRoutes[] {
  const buckets = new Map<
    string,
    { fromLocation: string; toLocation: string; count: number; kinds: Set<string>; bestSafety: number }
  >();
  for (const entry of routes) {
    const [a, b] =
      entry.fromLocation <= entry.toLocation
        ? [entry.fromLocation, entry.toLocation]
        : [entry.toLocation, entry.fromLocation];
    const key = `${a}|${b}`;
    const bucket = buckets.get(key);
    if (bucket === undefined) {
      buckets.set(key, {
        fromLocation: a,
        toLocation: b,
        count: 1,
        kinds: new Set([entry.route.kind]),
        bestSafety: entry.route.safety,
      });
      continue;
    }
    bucket.count += 1;
    bucket.kinds.add(entry.route.kind);
    bucket.bestSafety = Math.max(bucket.bestSafety, entry.route.safety);
  }
  return [...buckets.values()]
    .map((bucket) => ({
      fromLocation: bucket.fromLocation,
      toLocation: bucket.toLocation,
      count: bucket.count,
      kinds: [...bucket.kinds].sort(),
      bestSafety: bucket.bestSafety,
    }))
    .sort((left, right) => {
      if (left.fromLocation !== right.fromLocation) {
        return left.fromLocation < right.fromLocation ? -1 : 1;
      }
      if (left.toLocation !== right.toLocation) {
        return left.toLocation < right.toLocation ? -1 : 1;
      }
      return 0;
    });
}

/**
 * 数值一律转成字符串再上屏：契约声明 bigint，serde 实际发的是 number，
 * 两条路径都要能显示，且不许出现 `NaN` / `[object Object]`。
 */
export function asLiteral(value: number | bigint | null | undefined): string {
  if (typeof value === 'bigint') {
    return value.toString();
  }
  if (typeof value === 'number') {
    return Number.isFinite(value) ? String(value) : '未测量';
  }
  return '未测量';
}

/** 基点转百分比：`1200` → `12.0%`。留一位小数，不四舍五入成整数骗精度。 */
export function formatBp(bp: number | null | undefined): string {
  if (typeof bp !== 'number' || !Number.isFinite(bp)) {
    return '未测量';
  }
  return `${(bp / 100).toFixed(1)}%`;
}

/** 布局里某个地点的节点；不在这一区就返回 null（不吸到最近的节点）。 */
export function nodeOf(layout: RegionLayout, locationId: string): LocationNode | null {
  return layout.nodes.find((node) => node.location.id === locationId) ?? null;
}
