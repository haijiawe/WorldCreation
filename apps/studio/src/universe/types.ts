/**
 * Hand-written copy of the §4.3 star-map DTOs.
 *
 * WHY THIS COPY EXISTS (and when it must be deleted)
 * --------------------------------------------------
 * Every other wire shape in this app is imported from `@worldcreation/contracts`,
 * generated from the Rust DTOs by `just generate`. The star-map DTOs are not in
 * that generation yet: `tools/dev/contracts-gen` exports an explicit list of
 * types, and JOB-0006 slice 1 (which owns `crates/world-gen`) has not published
 * them there. Writing them down here is a deliberate, documented exception
 * granted by JOB-0006 §4.3.3 instead of inventing a second code-generation path.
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
 * The shapes are transcribed from `jobs/JOB-0006-universe-and-star-map/contract.md`
 * §4.3.1 verbatim, including which fields are 64-bit integers on the wire (they
 * travel as decimal STRINGS, never as `number`) and which are plain integers.
 */

/** `universe_map` request (§4.3.1). `cursor`/`limit` are plain nullable Options. */
export interface UniverseMapRequest {
  /** Decimal u64 as text: `"0"`, blanks, a leading `+` and non-decimals are refused. */
  readonly universe_seed: string;
  /** `"s<system_index>"`, echoed from a previous `next_cursor`; `null` = first page. */
  readonly cursor: string | null;
  /** Defaults to 16, maximum 64; 0 or >64 is `INVALID_ARGUMENT`, never a silent clamp. */
  readonly limit: number | null;
}

/** Totals of the whole universe, not of the page (§4.3.1). */
export interface UniverseTotals {
  readonly systems: number;
  readonly planets: number;
  readonly full: number;
  readonly reduced: number;
  readonly aggregate: number;
}

/** The star of one system. */
export interface StarRow {
  readonly name: string;
  /** One of `O B A F G K M`. */
  readonly spectral_class: string;
  readonly luminosity_milli: number;
  readonly age_gyr_milli: number;
}

/**
 * One planet as the star map shows it: no `detail`, ever (§4.3.2).
 *
 * `detail` on the generator record is the planet's whole `WorldOutput` (hundreds
 * of KB). It never crosses IPC; this type has no field for it on purpose.
 */
export interface PlanetRow {
  /** 26-char uppercase base32 entity id, opaque text. */
  readonly planet_id: string;
  readonly name: string;
  readonly orbit_index: number;
  /** `full` | `reduced` | `aggregate`. */
  readonly lod: string;
  /** `rocky` | `gas_giant` | `ice` | `ocean` | `barren`. */
  readonly kind: string;
  /**
   * `Fixed`'s Q20 raw integer, i.e. degrees Celsius × 2^20. NOT a float
   * temperature: dividing before sending would lose the low bits, so the page
   * receives the exact integer and scales it for display only.
   */
  readonly mean_temperature_milli_c: number;
  readonly mass_earth_milli: number;
  readonly has_life: boolean;
}

/** One system: its star and its planets in ascending `orbit_index`. */
export interface StarSystemRow {
  readonly system_index: number;
  /** Decimal u64 as text (the seed of the focused world of this system). */
  readonly world_seed: string;
  readonly star: StarRow;
  readonly planets: PlanetRow[];
}

/** One page of the star map (§4.3.1). Systems are ascending and contiguous. */
export interface UniverseMapPage {
  /** Decimal u64 as text, echoed back so a stale response cannot be mixed up. */
  readonly universe_seed: string;
  readonly generator_version: number;
  readonly dataset_version: number;
  readonly totals: UniverseTotals;
  readonly systems: StarSystemRow[];
  /** `null` when this page is the last one, including when it is exactly full. */
  readonly next_cursor: string | null;
  /** Planets dropped from this page to fit the payload budget; must match reality. */
  readonly truncated_planets: number;
}

/**
 * Field-name + wire-type maps, used only by `types.test.ts`.
 *
 * TypeScript erases the interfaces above at runtime, so "the DTO still has these
 * fields with these types" can only be asserted against something that survives
 * to runtime. These maps are that something: the test snapshots them, and the
 * `AssertKeys` checks below make a drift in either direction a compile error.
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
 * Compile-time proof that each field map covers exactly the interface's keys.
 *
 * `true` when the keys agree in both directions; `never` (an assignment error)
 * when a field was added to or removed from only one of the two.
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
 * Kept referenced so `noUnusedLocals` stays honest: these constants are static
 * assertions, not values the app reads.
 */
export const FIELD_LOCKS = [
  _requestKeys,
  _totalsKeys,
  _starKeys,
  _planetKeys,
  _systemKeys,
  _pageKeys,
] as const;

/** The `lod` values the wire may carry (§4.3.1). */
export const PLANET_LODS = ['full', 'reduced', 'aggregate'] as const;

/** The `kind` values the wire may carry (§4.3.1); the page colours the strip by these. */
export const PLANET_KINDS = ['rocky', 'gas_giant', 'ice', 'ocean', 'barren'] as const;

/** The spectral classes the wire may carry (§4.3.1). */
export const SPECTRAL_CLASSES = ['O', 'B', 'A', 'F', 'G', 'K', 'M'] as const;