/**
 * 星系视图的纯布局计算（不依赖 React、不依赖 DOM）。
 *
 * 为什么需要这一层：`docs/05-domain-runtime-contracts.md` 的星图 DTO 里，
 * 一个系统只有 `system_index` 和 `world_seed` 两个可用于定位的字段——
 * 宿主从来没有给过坐标（`crates/world-gen/src/universe.rs` 只生成 index 与种子）。
 * 所以这里的“位置”是**派生出来的展示布局**，不是世界坐标，也不是星图事实：
 *
 *   - 半径：由 `system_index` 在 [0, GALAXY_MAX_SYSTEMS) 上开方，越界为“未定位”；
 *   - 角度：黄金角 2.399963… 乘 index（连续索引天然散开，不会挤成一条射线）；
 *   - 抖动：`world_seed` 的 FNV-1a 哈希给半径和角度各加一点点偏移，
 *     让不同种子的同一索引不会完全重合。
 *
 * 全部是整数运算加 `Math.sqrt`，同一输入必然得到同一输出：界面可以随时重算，
 * 也不需要缓存。派生失败的系统（索引越界、种子不是十进制文本）不会堆到原点假装
 * 有位置，而是进“未定位”列表，并带上原因——把“画不出来”的原因说出来，比画在
 * 原点上更诚实。
 */
import type { StarSystemRow } from './types';

/** 一个展示坐标（SVG 用户单位，原点在 viewBox 中心）。 */
export interface GalaxyPoint {
  readonly x: number;
  readonly y: number;
}

/** 已定位的系统：数据行 + 派生出的展示坐标。 */
export interface PlottedSystem {
  readonly system: StarSystemRow;
  readonly point: GalaxyPoint;
}

/** 未能定位的系统：数据行 + 为什么画不出来。 */
export interface UnlocatedSystem {
  readonly system: StarSystemRow;
  readonly reason: string;
}

/** 布局结果：能画的按顺序排好，画不出来的也不再丢掉。 */
export interface GalaxyLayout {
  readonly located: readonly PlottedSystem[];
  readonly unlocated: readonly UnlocatedSystem[];
}

/** 派生坐标的判定结果。 */
export type SystemPlacement =
  | { readonly kind: 'located'; readonly point: GalaxyPoint }
  | { readonly kind: 'unlocated'; readonly reason: string };

/** 布局容量：超过这个索引的系统不进星系视图，直接进“未定位”。 */
export const GALAXY_MAX_SYSTEMS = 768;

/** 最近与最远的轨道半径，单位是 SVG 用户单位。 */
export const GALAXY_MIN_RADIUS = 40;
export const GALAXY_MAX_RADIUS = 420;

/** 黄金角 = π(3 - √5)，用来把连续索引铺成螺旋而不是同心圆。 */
export const GALAXY_GOLDEN_ANGLE = 2.399963229728653;

/** viewBox 是 920×920，原点居中，所以四个边界都是 ±460。 */
export const GALAXY_VIEW_BOX = '-460 -460 920 920';
export const GALAXY_HALF_EXTENT = 460;

/** 缩放范围与每档倍率；按钮和键盘共用同一套数字。 */
export const GALAXY_ZOOM_MIN = 0.4;
export const GALAXY_ZOOM_MAX = 4;
export const GALAXY_ZOOM_STEP = 1.25;

/** 键盘一次平移多少用户单位。 */
export const GALAXY_PAN_STEP = 40;

/** FNV-1a 的 32 位常量；只用来做确定性抖动，不做安全用途。 */
const FNV_OFFSET_BASIS = 2_166_136_261;
const FNV_PRIME = 16_777_619;

/** 单位区间的分母，写成常量避免魔法数字散落。 */
const UINT32_RANGE = 4_294_967_296;

/** 行星轨道：第一圈 13 单位，每圈 +5.5，最多到 74（再大就压到相邻系统了）。 */
const PLANET_ORBIT_BASE = 13;
const PLANET_ORBIT_STEP = 5.5;
const PLANET_ORBIT_MAX = 74;

/** 十进制非负整数：`world_seed` 在 DTO 里就是一段十进制文本。 */
const SEED_PATTERN = /^\d+$/;

/**
 * 32 位 FNV-1a。逐 UTF-16 码元异或再乘，全程 `>>> 0` 保持无符号，
 * 因此同一字符串在任何引擎上都得到同一个整数。
 */
function hashText(text: string): number {
  let hash = FNV_OFFSET_BASIS;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, FNV_PRIME) >>> 0;
  }
  return hash >>> 0;
}

/** 保留两位小数：坐标只是画图用，两位足够，也便于测试断言。 */
function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

/**
 * 把一个系统行换算成展示坐标，或说明为什么不能。
 *
 * 拒绝的三种情况都不是“坏数据”（解码器已经放行），而是**这一层画不出来**：
 * 索引不是非负安全整数、索引超出布局容量、种子不是十进制文本。
 */
export function placeSystem(system: StarSystemRow): SystemPlacement {
  const index = system.system_index;
  if (!Number.isSafeInteger(index) || index < 0) {
    return { kind: 'unlocated', reason: 'system_index 不是非负安全整数，无法派生位置' };
  }
  if (index >= GALAXY_MAX_SYSTEMS) {
    return {
      kind: 'unlocated',
      reason: `system_index 超出布局容量 ${GALAXY_MAX_SYSTEMS}，本视图不为它编造位置`,
    };
  }
  if (!SEED_PATTERN.test(system.world_seed)) {
    return { kind: 'unlocated', reason: 'world_seed 不是十进制文本，无法用于派生抖动' };
  }

  const hash = hashText(system.world_seed);
  // 开方让内圈更密、外圈更疏：中心亮、边缘淡，接近真实的星系观感。
  const radialFraction = Math.sqrt((index + 0.5) / GALAXY_MAX_SYSTEMS);
  const radialJitter = ((hash % 1000) / 1000 - 0.5) * 14;
  const radius = GALAXY_MIN_RADIUS + (GALAXY_MAX_RADIUS - GALAXY_MIN_RADIUS) * radialFraction + radialJitter;

  const angleJitter = ((hash >>> 10) % 4096) / 4096 - 0.5;
  const angle = index * GALAXY_GOLDEN_ANGLE + angleJitter * 0.35;

  return {
    kind: 'located',
    point: {
      x: round2(Math.cos(angle) * radius),
      y: round2(Math.sin(angle) * radius),
    },
  };
}

/**
 * 一次算完整页系统的布局。
 *
 * 输入顺序被保留（解码器已保证 `system_index` 升序），不排序、不去重：
 * 视图不做数据层已经保证的事，也不给“顺序”再加一层解释。
 */
export function layoutGalaxy(systems: readonly StarSystemRow[]): GalaxyLayout {
  const located: PlottedSystem[] = [];
  const unlocated: UnlocatedSystem[] = [];

  for (const system of systems) {
    const placement = placeSystem(system);
    if (placement.kind === 'located') {
      located.push({ system, point: placement.point });
    } else {
      unlocated.push({ system, reason: placement.reason });
    }
  }

  return { located, unlocated };
}

/** 行星轨道半径：按 `orbit_index` 线性外扩，封顶后仍留在自己的系统内。 */
export function planetOrbitRadius(orbitIndex: number): number {
  if (!Number.isSafeInteger(orbitIndex) || orbitIndex < 0) {
    return PLANET_ORBIT_BASE;
  }
  return Math.min(PLANET_ORBIT_BASE + orbitIndex * PLANET_ORBIT_STEP, PLANET_ORBIT_MAX);
}

/** 行星在轨道上的角度：由 `planet_id` 派生，稳定且不需要保存。 */
export function planetAngle(planetId: string): number {
  const hash = hashText(planetId);
  return (hash / UINT32_RANGE) * Math.PI * 2;
}

/** 恒星画多大：光谱型越早（O、B）越亮越大。未知光谱型退回中性半径。 */
const STAR_RADII: Readonly<Record<string, number>> = {
  O: 11,
  B: 10,
  A: 9.5,
  F: 8.5,
  G: 7.5,
  K: 6.5,
  M: 5.5,
};

export function starRadius(spectralClass: string): number {
  return STAR_RADII[spectralClass] ?? 6;
}

/**
 * 光谱型的 CSS 修饰名。已知七类原样小写，其余统一为 `unknown`，
 * 避免把任意字符串拼进 className。
 */
const SPECTRAL_CLASSES: readonly string[] = ['O', 'B', 'A', 'F', 'G', 'K', 'M'];

export function spectralModifier(spectralClass: string): string {
  return SPECTRAL_CLASSES.includes(spectralClass) ? spectralClass.toLowerCase() : 'unknown';
}

/** 把缩放值夹到 [GALAXY_ZOOM_MIN, GALAXY_ZOOM_MAX]。 */
export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) {
    return 1;
  }
  return Math.min(GALAXY_ZOOM_MAX, Math.max(GALAXY_ZOOM_MIN, zoom));
}

/** 视图变换：平移单位是用户单位，缩放围绕原点。 */
export interface GalaxyView {
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
}

export const GALAXY_INITIAL_VIEW: GalaxyView = { zoom: 1, panX: 0, panY: 0 };

/** 生成 `<g>` 的 transform 字符串；集中一处，测试也只断言这一处。 */
export function viewTransform(view: GalaxyView): string {
  return `translate(${view.panX} ${view.panY}) scale(${view.zoom})`;
}
