/**
 * 地图的视图状态与坐标换算（纯函数，不碰 DOM）。
 *
 * 为什么单独一个文件：缩放和平移是唯一「算错了但看不出来」的部分——拖动时
 * 光标与格子错位半格，看上去像地图数据错了。这里把它抽成可测的纯函数，
 * 组件只负责把事件喂进来。
 *
 * ## 坐标有三层，别混
 *
 * 1. **栅格坐标** `(x, y)`：region 在模型里的地址，整数，原点左上。这是世界的事实。
 * 2. **内容坐标** `(ux, uy)`：SVG 用户单位。一格 = `MAP_CELL`，四周留 `MAP_GUTTER`。
 * 3. **屏幕坐标**：浏览器的像素。屏幕 → 内容要经过 viewBox 缩放与本视图的 zoom/pan。
 *
 * 变换只有一条：`screen = user * zoom + pan`。所以 `user = (screen - pan) / zoom`。
 * 所有换算都从这条式子派生，不在别处出现第二个版本。
 */

/** 平移与缩放。`panX`/`panY` 的单位是 SVG 用户单位，不是像素。 */
export interface MapViewState {
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
}

/** 一格多少用户单位。 */
export const MAP_CELL = 132;

/** 内容四周留白：给最外圈的格子标题留位置，也让「边缘之外」仍可点击拖动。 */
export const MAP_GUTTER = 28;

/** 初始视图：不缩放、不平移。是否「刚好铺满」由 `fitZoom()` 决定，那是显示层的事。 */
export const MAP_VIEW_INITIAL: MapViewState = { zoom: 1, panX: 0, panY: 0 };

export const MAP_ZOOM_MIN = 0.5;
export const MAP_ZOOM_MAX = 8;

/** 一次按钮/按键缩放的倍率。 */
export const MAP_ZOOM_STEP = 1.25;

/** 一次方向键平移的用户单位。 */
export const MAP_PAN_STEP = 36;

/** 两位小数：避免拖动累积出 1e-14 之类的尾巴，也让快照稳定。 */
export function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

/** 把 zoom 夹进 `[MAP_ZOOM_MIN, MAP_ZOOM_MAX]`；非有限数退回 1。 */
export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) {
    return 1;
  }
  return round2(Math.min(MAP_ZOOM_MAX, Math.max(MAP_ZOOM_MIN, zoom)));
}

/** 平移。参数是用户单位，正数向右/向下。 */
export function panBy(view: MapViewState, dx: number, dy: number): MapViewState {
  return {
    zoom: view.zoom,
    panX: round2(view.panX + dx),
    panY: round2(view.panY + dy),
  };
}

/**
 * 以某个内容点为锚缩放：锚点在屏幕上的位置保持不动。
 *
 * 推导：锚点 `a` 缩放后仍在原处 ⇒ `a*z + pan' = a*z' + pan`
 * ⇒ `pan' = a - (a - pan) * (z'/z)`。忘了这一项，滚轮缩放就会「跑偏」。
 */
export function zoomAt(
  view: MapViewState,
  factor: number,
  anchorX: number,
  anchorY: number,
): MapViewState {
  if (!Number.isFinite(factor) || factor <= 0) {
    return view;
  }
  const zoom = clampZoom(view.zoom * factor);
  const ratio = zoom / view.zoom;
  return {
    zoom,
    panX: round2(anchorX - (anchorX - view.panX) * ratio),
    panY: round2(anchorY - (anchorY - view.panY) * ratio),
  };
}

/** 内容的总尺寸（含四周留白）。没有格子时也返回留白，避免 0 宽高。 */
export function contentExtent(columns: number, rows: number): { width: number; height: number } {
  const cols = Number.isFinite(columns) ? Math.max(0, Math.trunc(columns)) : 0;
  const rowsCount = Number.isFinite(rows) ? Math.max(0, Math.trunc(rows)) : 0;
  return {
    width: cols * MAP_CELL + MAP_GUTTER * 2,
    height: rowsCount * MAP_CELL + MAP_GUTTER * 2,
  };
}

/** 第 `x` 列、第 `y` 行的左上角（内容坐标）。 */
export function cellOrigin(x: number, y: number): { left: number; top: number } {
  return { left: MAP_GUTTER + x * MAP_CELL, top: MAP_GUTTER + y * MAP_CELL };
}

/** 格子的中心（内容坐标），用于摆放地点圆点与标签。 */
export function cellCenter(x: number, y: number): { cx: number; cy: number } {
  const { left, top } = cellOrigin(x, y);
  return { cx: left + MAP_CELL / 2, cy: top + MAP_CELL / 2 };
}

/**
 * 内容坐标落在哪一格。
 *
 * 越界返回 `null`：留白区、地图外的空白都不算任何一格——把它算成最近的一格，
 * 悬停读数就会指着远处报名字。
 */
export function cellOf(
  ux: number,
  uy: number,
  columns: number,
  rows: number,
): { x: number; y: number } | null {
  const cols = Number.isFinite(columns) ? Math.trunc(columns) : 0;
  const rowsCount = Number.isFinite(rows) ? Math.trunc(rows) : 0;
  if (cols <= 0 || rowsCount <= 0) {
    return null;
  }
  const x = Math.floor((ux - MAP_GUTTER) / MAP_CELL);
  const y = Math.floor((uy - MAP_GUTTER) / MAP_CELL);
  if (x < 0 || y < 0 || x >= cols || y >= rowsCount) {
    return null;
  }
  return { x, y };
}

/**
 * 屏幕坐标 → 内容坐标。
 *
 * `scale` 是「一个屏幕像素等于多少用户单位」，由调用方从
 * `getBoundingClientRect()` 与 viewBox 宽度算出（jsdom 没有布局，那里会退回 1）。
 * zoom 与 pan 都在这里消费，调用方不必再自己除一次。
 */
export function screenToUser(
  screenX: number,
  screenY: number,
  view: MapViewState,
  scale: number,
): { ux: number; uy: number } {
  const perUnit = Number.isFinite(scale) && scale > 0 ? scale : 1;
  return {
    ux: (screenX * perUnit - view.panX) / view.zoom,
    uy: (screenY * perUnit - view.panY) / view.zoom,
  };
}
