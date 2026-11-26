/**
 * 地图换算的表驱动测试。
 *
 * 这些数字不是「跑出来的」而是**手算的**：锚点不动的公式只有一条，
 * 如果哪天有人在 zoomAt 里少乘 ratio，下面的用例会立刻指出来。
 */
import { describe, expect, it } from 'vitest';

import {
  MAP_CELL,
  MAP_GUTTER,
  MAP_ZOOM_MAX,
  MAP_ZOOM_MIN,
  MAP_VIEW_INITIAL,
  cellCenter,
  cellOf,
  cellOrigin,
  clampZoom,
  contentExtent,
  panBy,
  round2,
  screenToUser,
  zoomAt,
} from './mapView';

describe('clampZoom', () => {
  it.each([
    [1, 1],
    [0.2, MAP_ZOOM_MIN],
    [99, MAP_ZOOM_MAX],
    [Number.NaN, 1],
    [Number.POSITIVE_INFINITY, 1],
  ])('%s → %s', (input, expected) => {
    expect(clampZoom(input)).toBe(expected);
  });
});

describe('panBy', () => {
  it('只动位置，不动缩放', () => {
    expect(panBy(MAP_VIEW_INITIAL, 10, -4)).toEqual({ zoom: 1, panX: 10, panY: -4 });
  });

  it('累加并保留两位小数', () => {
    expect(panBy({ zoom: 2, panX: 0.004, panY: 0 }, 0.006, 0)).toEqual({
      zoom: 2,
      panX: 0.01,
      panY: 0,
    });
  });
});

describe('zoomAt', () => {
  it('锚点在屏幕上不动', () => {
    const before = { zoom: 1, panX: 0, panY: 0 };
    const anchor = 100;
    const after = zoomAt(before, 2, anchor, anchor);
    // 变换：screen = user * zoom + pan。锚点缩放前后必须落在同一屏幕位置。
    const screenBefore = (anchor - before.panX) / before.zoom;
    const screenAfter = (anchor - after.panX) / after.zoom;
    expect(round2(screenAfter)).toBe(round2(screenBefore));
    expect(after.zoom).toBe(2);
    expect(after.panX).toBe(-100);
  });

  it('缩放夹上限：到顶后 pan 也不再漂移', () => {
    const atMax = zoomAt({ zoom: MAP_ZOOM_MAX, panX: 3, panY: 5 }, 4, 50, 50);
    expect(atMax).toEqual({ zoom: MAP_ZOOM_MAX, panX: 3, panY: 5 });
  });

  it('非法倍率原样返回，而不是把视图弄成 NaN', () => {
    const view = { zoom: 1.5, panX: 2, panY: -2 };
    expect(zoomAt(view, 0, 10, 10)).toBe(view);
    expect(zoomAt(view, Number.NaN, 10, 10)).toBe(view);
  });
});

describe('contentExtent / cellOrigin / cellCenter', () => {
  it('两列三行：尺寸含四周留白', () => {
    expect(contentExtent(2, 3)).toEqual({
      width: 2 * MAP_CELL + MAP_GUTTER * 2,
      height: 3 * MAP_CELL + MAP_GUTTER * 2,
    });
  });

  it('0 格时仍有留白，不会出现 0 宽高', () => {
    expect(contentExtent(0, 0)).toEqual({ width: MAP_GUTTER * 2, height: MAP_GUTTER * 2 });
  });

  it('原点在留白之后，中心再加半格', () => {
    expect(cellOrigin(0, 0)).toEqual({ left: MAP_GUTTER, top: MAP_GUTTER });
    expect(cellOrigin(2, 1)).toEqual({ left: MAP_GUTTER + 2 * MAP_CELL, top: MAP_GUTTER + MAP_CELL });
    expect(cellCenter(0, 0)).toEqual({
      cx: MAP_GUTTER + MAP_CELL / 2,
      cy: MAP_GUTTER + MAP_CELL / 2,
    });
  });
});

describe('cellOf', () => {
  it('格子内部任意一点都落到同一格（含边界）', () => {
    expect(cellOf(MAP_GUTTER, MAP_GUTTER, 3, 2)).toEqual({ x: 0, y: 0 });
    expect(cellOf(MAP_GUTTER + MAP_CELL - 0.01, MAP_GUTTER + MAP_CELL - 0.01, 3, 2)).toEqual({
      x: 0,
      y: 0,
    });
    expect(cellOf(MAP_GUTTER + MAP_CELL, MAP_GUTTER + MAP_CELL, 3, 2)).toEqual({ x: 1, y: 1 });
  });

  it('留白与地图之外返回 null，而不是最近的一格', () => {
    expect(cellOf(MAP_GUTTER - 1, MAP_GUTTER + 1, 3, 2)).toBeNull();
    expect(cellOf(MAP_GUTTER + 1, MAP_GUTTER - 1, 3, 2)).toBeNull();
    expect(cellOf(MAP_GUTTER + 3 * MAP_CELL, MAP_GUTTER, 3, 2)).toBeNull();
    expect(cellOf(MAP_GUTTER, MAP_GUTTER + 2 * MAP_CELL, 3, 2)).toBeNull();
  });

  it('没有格子时任何点都不属于任何格', () => {
    expect(cellOf(0, 0, 0, 0)).toBeNull();
  });
});

describe('screenToUser', () => {
  it('未缩放未平移时是恒等（scale = 1）', () => {
    expect(screenToUser(40, 60, MAP_VIEW_INITIAL, 1)).toEqual({ ux: 40, uy: 60 });
  });

  it('zoom 与 pan 都参与：screen = user * zoom + pan 的逆运算', () => {
    const view = { zoom: 2, panX: 10, panY: -20 };
    const user = { ux: 30, uy: 40 };
    const screenX = user.ux * view.zoom + view.panX;
    const screenY = user.uy * view.zoom + view.panY;
    expect(screenToUser(screenX, screenY, view, 1)).toEqual(user);
  });

  it('scale 把屏幕像素换成用户单位；非法 scale 退回 1', () => {
    expect(screenToUser(100, 100, MAP_VIEW_INITIAL, 0.5)).toEqual({ ux: 50, uy: 50 });
    expect(screenToUser(100, 100, MAP_VIEW_INITIAL, 0)).toEqual({ ux: 100, uy: 100 });
    expect(screenToUser(100, 100, MAP_VIEW_INITIAL, Number.NaN)).toEqual({ ux: 100, uy: 100 });
  });
});
