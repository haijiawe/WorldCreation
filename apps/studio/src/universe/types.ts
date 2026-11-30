/**
 * §4.3 星图 DTO 的手写副本。
 *
 * 为什么存在这份副本（以及它何时必须被删除）
 * --------------------------------------------------
 * 本应用中所有其他线上形状都从 `@worldcreation/contracts` 导入，
 * 由 `just generate` 从 Rust DTO 生成。星图 DTO 目前还不在
 * 该生成流程中：`tools/dev/contracts-gen` 导出的是一个显式类型清单，
 * 而 JOB-0006 切片 1（其拥有 `crates/world-gen`）尚未把它们
 * 发布到那里。在此写出它们是一项有意的、有文档记录的例外，
 * 由 JOB-0006 §4.3.3 批准，而不是另造第二条代码生成路径。
 *
 * 收口条件（CLOSING CONDITION）—— 满足后必须改成本文件的 import，不要保留副本：
 *   主理人把 `UniverseMapRequest` / `UniverseMapPage` / `UniverseTotals` /
 *   `StarSystemRow` / `StarRow` / `PlanetRow` 加进 `tools/dev/contracts-gen` 的
 *   `exported_types` 清单、跑 `just generate`，并把
 *   `packages/contracts/src/contract.test.ts` 的 `FROZEN_EXPORTED_TYPES` 同步更新；
 *   然后本文件的 interface 全部删除，改为
 *   `import type { ... } from '@worldcreation/contracts'`。
 *   在那之前，`types.test.ts` 逐字段锁定下面这些名字与类型：任何一边漂移都会红。
 *
 * 这些形状逐字抄录自 `jobs/JOB-0006-universe-and-star-map/contract.md`
 * §4.3.1，包括哪些字段在线上是 64 位整数（它们
 * 以十进制 STRINGS 传输，绝不用 `number`）以及哪些是普通整数。
 */

/** `universe_map` 请求（§4.3.1）。`cursor`/`limit` 是普通的可空 Option。 */
export interface UniverseMapRequest {
  /** 十进制 u64 文本：`"0"` 可接受，空白、前导 `+` 与非十进制一律拒绝。 */
  readonly universe_seed: string;
  /** `"s<system_index>"`，从上一页的 `next_cursor` 回显；`null` = 第一页。 */
  readonly cursor: string | null;
  /** 默认 16，最大 64；0 或 >64 是 `INVALID_ARGUMENT`，绝不静默钳位。 */
  readonly limit: number | null;
}

/** 整个 universe 的合计，不是本页的（§4.3.1）。 */
export interface UniverseTotals {
  readonly systems: number;
  readonly planets: number;
  readonly full: number;
  readonly reduced: number;
  readonly aggregate: number;
}

/** 某个系统的恒星。 */
export interface StarRow {
  readonly name: string;
  /** `O B A F G K M` 之一。 */
  readonly spectral_class: string;
  readonly luminosity_milli: number;
  readonly age_gyr_milli: number;
}

/**
 * 星图所显示的那颗行星：永远不含 `detail`（§4.3.2）。
 *
 * 生成器记录上的 `detail` 是该行星完整的 `WorldOutput`（数百
 * KB）。它绝不跨 IPC 传输；本类型故意没有为它留字段。
 */
export interface PlanetRow {
  /** 26 字符大写 base32 实体 id，不透明文本。 */
  readonly planet_id: string;
  readonly name: string;
  readonly orbit_index: number;
  /** `full` | `reduced` | `aggregate`. */
  readonly lod: string;
  /** `rocky` | `gas_giant` | `ice` | `ocean` | `barren`. */
  readonly kind: string;
  /**
   * `Fixed` 的 Q20 原始整数，即摄氏度 × 2^20。不是浮点
   * 温度：发送前做除法会丢失低位，因此页面
   * 收到的是精确整数，只在显示时才做换算。
   */
  readonly mean_temperature_milli_c: number;
  readonly mass_earth_milli: number;
  readonly has_life: boolean;
}

/** 一个系统：它的恒星与按 `orbit_index` 升序排列的行星。 */
export interface StarSystemRow {
  readonly system_index: number;
  /** 十进制 u64 文本（该系统焦点世界的种子）。 */
  readonly world_seed: string;
  readonly star: StarRow;
  readonly planets: PlanetRow[];
}

/** 星图的一页（§4.3.1）。系统按升序且连续。 */
export interface UniverseMapPage {
  /** 十进制 u64 文本，回显回来，避免把过期响应混进来。 */
  readonly universe_seed: string;
  readonly generator_version: number;
  readonly dataset_version: number;
  readonly totals: UniverseTotals;
  readonly systems: StarSystemRow[];
  /** 本页是最后一页时为 `null`，恰好填满时也是。 */
  readonly next_cursor: string | null;
  /** 为满足 payload 预算而本页丢掉的行星数；必须与事实一致。 */
  readonly truncated_planets: number;
}

/**
 * 字段名 + 线上类型映射，仅由 `types.test.ts` 使用。
 *
 * TypeScript 在运行时会擦除上面的 interface，因此「该 DTO 仍有这些
 * 具有这些类型的字段」只能针对能存活到
 * 运行时的东西来断言。这些映射就是那个东西：测试对它们做快照，而
 * 下面的 `AssertKeys` 检查让任一方向的漂移都成为编译错误。
 */
export const UNIVERSE_MAP_REQUEST_FIELDS = {
  universe_seed: 'string',
  cursor: 'string | null',
  limit: 'number | null',
} as const;

export const UNIVERSE_TOTALS_FIELDS = {
  systems: 'number',
  planets: 'number',
  full: 'number',
  reduced: 'number',
  aggregate: 'number',
} as const;

export const STAR_ROW_FIELDS = {
  name: 'string',
  spectral_class: 'string',
  luminosity_milli: 'number',
  age_gyr_milli: 'number',
} as const;

export const PLANET_ROW_FIELDS = {
  planet_id: 'string',
  name: 'string',
  orbit_index: 'number',
  lod: 'string',
  kind: 'string',
  mean_temperature_milli_c: 'number',
  mass_earth_milli: 'number',
  has_life: 'boolean',
} as const;

export const STAR_SYSTEM_ROW_FIELDS = {
  system_index: 'number',
  world_seed: 'string',
  star: 'StarRow',
  planets: 'PlanetRow[]',
} as const;

export const UNIVERSE_MAP_PAGE_FIELDS = {
  universe_seed: 'string',
  generator_version: 'number',
  dataset_version: 'number',
  totals: 'UniverseTotals',
  systems: 'StarSystemRow[]',
  next_cursor: 'string | null',
  truncated_planets: 'number',
} as const;

/**
 * 编译期证明：每个字段映射恰好覆盖该 interface 的键。
 *
 * 双向都一致时为 `true`；否则为 `never`（产生赋值错误），
 * 条件是某个字段只在两者之一被新增或删除。
 */
type AssertSameKeys<Shape extends Record<string, string>, Type> =
  [keyof Shape] extends [keyof Type]
    ? [keyof Type] extends [keyof Shape]
      ? true
      : never
    : never;

const _requestKeys: AssertSameKeys<typeof UNIVERSE_MAP_REQUEST_FIELDS, UniverseMapRequest> = true;
const _totalsKeys: AssertSameKeys<typeof UNIVERSE_TOTALS_FIELDS, UniverseTotals> = true;
const _starKeys: AssertSameKeys<typeof STAR_ROW_FIELDS, StarRow> = true;
const _planetKeys: AssertSameKeys<typeof PLANET_ROW_FIELDS, PlanetRow> = true;
const _systemKeys: AssertSameKeys<typeof STAR_SYSTEM_ROW_FIELDS, StarSystemRow> = true;
const _pageKeys: AssertSameKeys<typeof UNIVERSE_MAP_PAGE_FIELDS, UniverseMapPage> = true;

/**
 * 保持被引用，让 `noUnusedLocals` 保持诚实：这些常量是静态
 * 断言，并非应用读取的取值。
 */
export const FIELD_LOCKS = [
  _requestKeys,
  _totalsKeys,
  _starKeys,
  _planetKeys,
  _systemKeys,
  _pageKeys,
] as const;

/** wire 上可能出现的 `lod` 取值（§4.3.1）。 */
export const PLANET_LODS = ['full', 'reduced', 'aggregate'] as const;

/** wire 上可能出现的 `kind` 取值（§4.3.1）；页面按这些值给条带上色。 */
export const PLANET_KINDS = ['rocky', 'gas_giant', 'ice', 'ocean', 'barren'] as const;

/** wire 上可能出现的光谱型（§4.3.1）。 */
export const SPECTRAL_CLASSES = ['O', 'B', 'A', 'F', 'G', 'K', 'M'] as const;