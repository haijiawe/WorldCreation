/**
 * §4.3 星图的唯一传输接缝。
 *
 * 本视图中 `invoke` 在全应用只在一处被调用（就在这里），因此
 * 页面及其 hook 从不接触 Tauri，测试可以注入桩而无需
 * mock 桥接层——这与 `projection/client.ts` 对世界遵循的规则相同。
 * page.
 *
 * wire 命令与参数形状（JOB-0006 §4.3.1）：
 *
 *   wire 命令为 invoke('universe_map', { universe_seed, cursor, limit })
 *     返回 -> UniverseMapPage
 *
 * 决定——请求在此处以及 `app-api` 中都会被校验。
 * §4.3 规定非法的 seed/cursor/limit 属 `INVALID_ARGUMENT`；该规则是
 * *请求*的属性，因此客户端在往返之前就拒绝它，并通过与后端相同的
 * 通过与后端会产生的相同的类型化错误上报。后端侧的校验
 * backend check stays authoritative (a hand-rolled caller can still reach it);
 * 这里只把一类用户可见的失败变成即时、离线的
 * 提示。两半都由测试钉住（此处的 `client.test.ts`，以及
 * 那边的 `crates/app-api/tests/universe_map.rs`）。
 *
 * 决定——`limit` 绝不静默截断。
 * §4.3 禁止截断越界的 `limit`；上限（64）被导出，
 * so the page can disable "加载更多" instead of asking for a page it will not get.
 *
 * 本文件执行的解码规则（每条都由 `client.test.ts` 钉住）：
 *
 * - `universe_seed` 与 `world_seed` 必须以十进制字符串到达；JSON
 *   数字会被拒绝而不是被强制转换，因为超过 2^53 的 u64 到那时
 *   早已丢失精度。
 * - `mean_temperature_milli_c` 必须是整数且原样保留。
 *   它是 `Fixed` 的 Q20 原始值，不是度数：客户端从不除以它，因此
 *   在页面决定如何渲染之前不会丢失精度。
 * - `next_cursor` 必须存在且为 `string | null`（一个未加
 *   `skip_serializing_if` 的裸 `Option`）；非 null 的游标必须匹配 `s<正十进制数>`。
 * - `lod`、`kind` 与 `spectral_class` 必须留在冻结集合内。
 * - 系统以严格递增且连续的 `system_index` 到达，行星以递增的
 *   `orbit_index` 到达（§4.3.1）：跳过或重复某个系统的页面是
 *   契约违规，而不是可以静默排序掉的东西。
 * - 页面必须回显所请求的 seed；不匹配会把一个
 *   universe 显示在另一个 seed 的标题下。
 * - 这里不读取也不期待 `detail`（§4.3.2）：该类型没有此字段。
 */
import { invoke } from '@tauri-apps/api/core';

import {
  PLANET_KINDS,
  PLANET_LODS,
  SPECTRAL_CLASSES,
  type PlanetRow,
  type StarRow,
  type StarSystemRow,
  type UniverseMapPage,
  type UniverseTotals,
} from './types';

/** 本页面使用的星图命令。 */
export const UNIVERSE_MAP_COMMAND = 'universe_map';

/** §4.3.1：调用方传 `null` 时 `limit` 默认为 16 个星系。 */
export const UNIVERSE_MAP_DEFAULT_LIMIT = 16;

/** §4.3.1：`limit` 高于此值即 `INVALID_ARGUMENT`，绝不静默截断。 */
export const UNIVERSE_MAP_MAX_LIMIT = 64;

/** 一页星图对调用方暴露的选项。 */
export interface UniverseMapOptions {
  /** 以文本承载的十进制 u64；客户端拒绝 `"0"`、空白和非十进制串。 */
  readonly universeSeed: string;
  /** `null` 或省略表示请求第一页；否则原样回传先前的 `next_cursor`。 */
  readonly cursor?: string | null;
  /** 请求的星系数量；省略时发送 `null`，由后端应用 16。 */
  readonly limit?: number | null;
}

/** 只读星图客户端。只有一个方法：该视图没有参数化。 */
export interface UniverseMapClient {
  loadUniverseMap(options: UniverseMapOptions): Promise<UniverseMapPage>;
}

/**
 * 星图页与冻结的 §4.3 DTO 不匹配。
 *
 * 与传输层的 `ApiError` 相区别：重试无法修复 schema 不匹配，因此
 * `universe/errors.ts` 将其渲染为不可重试的契约失败。
 */
export class UniverseDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'UniverseDecodeError';
  }
}

/**
 * 本客户端拒绝发送的请求。
 *
 * 对应 `app-api` 针对星图的 `INVALID_ARGUMENT`：同样检查那三个输入
 * （seed、cursor、limit），因此无论缺陷是在离线侧还是
 * 在 IPC 另一侧捕获，用户看到的都是同一类提示。
 */
export class UniverseRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'UniverseRequestError';
  }
}

/**
 * §4.3.1：seed 是十进制 u64，而 `"0"` 不指向任何 universe。
 *
 * 在此拒绝意味着拼写错误能被立即回应；同一输入若来自
 * 其他调用方，也会在 `app-api` 中以 `INVALID_ARGUMENT` 被拒。
 */
export function requireUniverseSeed(seed: string, what = 'universe_seed'): string {
  if (typeof seed !== 'string' || !/^[1-9]\d*$/.test(seed)) {
    throw new UniverseRequestError(
      `${what} must be a decimal u64 without leading zeros, blanks or a sign (got ${JSON.stringify(
        String(seed),
      )}); "0" names no universe (contract §4.3.1)`,
    );
  }
  return seed;
}

/** §4.3.1：游标由后端铸成 `s<正十进制>`。 */
export function requireUniverseCursor(cursor: string | null): string | null {
  if (cursor === null) {
    return null;
  }
  if (typeof cursor !== 'string' || !/^s[1-9]\d*$/.test(cursor)) {
    throw new UniverseRequestError(
      `cursor must be a next_cursor minted by a previous page ("s<system_index>", got ${JSON.stringify(
        String(cursor),
      )}) (contract §4.3.1)`,
    );
  }
  return cursor;
}

/** §4.3.1：`limit` 为 1..=64 闭区间；越界会被拒绝，绝不截断。 */
export function requireUniverseLimit(limit: number | null): number | null {
  if (limit === null) {
    return null;
  }
  if (!Number.isInteger(limit) || limit < 1 || limit > UNIVERSE_MAP_MAX_LIMIT) {
    throw new UniverseRequestError(
      `limit must be an integer in 1..=${UNIVERSE_MAP_MAX_LIMIT}, got ${String(
        limit,
      )} (contract §4.3.1)`,
    );
  }
  return limit;
}

/**
 * 由调用方选项构建 wire 请求。
 *
 * 形状是逐字段写出的 `UniverseMapRequest`，因此当这些 DTO
 * 移入 `@worldcreation/contracts`（见 `types.ts`）时，这会变成编译
 * 错误，而不是一个静默不同的 payload。
 */
function buildWireRequest(options: UniverseMapOptions) {
  return {
    universe_seed: requireUniverseSeed(options.universeSeed),
    cursor: requireUniverseCursor(options.cursor ?? null),
    limit: requireUniverseLimit(options.limit ?? null),
  };
}

/** 生产客户端：一次轻薄的 `invoke`，带解码与类型守卫。 */
export function createTauriUniverseClient(): UniverseMapClient {
  return {
    async loadUniverseMap(options) {
      const request = buildWireRequest(options);
      const raw = await invoke<unknown>(UNIVERSE_MAP_COMMAND, request);
      const page = parseUniverseMapPage(raw);

      // 页面必须属于所请求的 seed：否则过期或
      // 错乱的响应会把另一个 universe 渲染在此标题下。
      if (page.universe_seed !== request.universe_seed) {
        throw new UniverseDecodeError(
          `universe_map.universe_seed is ${page.universe_seed} but the request asked for ${request.universe_seed}`,
        );
      }
      return page;
    },
  };
}

/** 模拟客户端所服务的 universe；总数由派生得出，从不传入。 */
export interface MockUniverseData {
  readonly universeSeed: string;
  readonly generatorVersion?: number;
  readonly datasetVersion?: number;
  readonly systems: readonly StarSystemRow[];
  /** 模拟假装为满足预算而丢弃的星球数；默认 0。 */
  readonly truncatedPlanets?: number;
  /** 模拟在请求上限之上再加的上限；默认为真实的 64。 */
  readonly maxLimit?: number;
}

/**
 * 供组件测试使用的确定性内存星图。
 *
 * 其分页方式与 `app-api` 完全一致——每页 `limit` 个系统，游标为
 * `s<下一个 system_index>`，最后一页即使恰好满页也返回 `null`——
 * 因此页面的“加载更多”路径无需 IPC 即可被覆盖。
 */
export function createMockUniverseMapClient(data: MockUniverseData): UniverseMapClient {
  const totals = totalsOf(data.systems);

  return {
    async loadUniverseMap(options) {
      const seed = requireUniverseSeed(options.universeSeed);
      const limit = requireUniverseLimit(options.limit ?? null) ?? UNIVERSE_MAP_DEFAULT_LIMIT;
      const cursor = requireUniverseCursor(options.cursor ?? null);
      const cap = data.maxLimit ?? UNIVERSE_MAP_MAX_LIMIT;
      const pageSize = Math.min(limit, cap);

      if (seed !== data.universeSeed) {
        throw new UniverseDecodeError(
          `the mock universe has seed ${data.universeSeed}, not ${seed}`,
        );
      }

      const start = cursor === null ? 0 : Number(cursor.slice(1));
      if (start > data.systems.length) {
        throw new UniverseRequestError(
          `cursor ${cursor} points past the ${data.systems.length} systems of this universe`,
        );
      }

      const end = Math.min(start + pageSize, data.systems.length);
      return {
        universe_seed: data.universeSeed,
        generator_version: data.generatorVersion ?? 1,
        dataset_version: data.datasetVersion ?? 1,
        totals,
        systems: data.systems.slice(start, end).map(cloneSystem),
        next_cursor: end < data.systems.length ? `s${end}` : null,
        truncated_planets: data.truncatedPlanets ?? 0,
      };
    },
  };
}

function totalsOf(systems: readonly StarSystemRow[]): UniverseTotals {
  const totals: UniverseTotals = { systems: systems.length, ...{ planets: 0, full: 0, reduced: 0, aggregate: 0 } };
  const mutable = { ...totals };
  for (const system of systems) {
    for (const planet of system.planets) {
      mutable.planets += 1;
      if (planet.lod === 'full') {
        mutable.full += 1;
      } else if (planet.lod === 'reduced') {
        mutable.reduced += 1;
      } else {
        mutable.aggregate += 1;
      }
    }
  }
  return mutable;
}

function cloneSystem(system: StarSystemRow): StarSystemRow {
  return {
    system_index: system.system_index,
    world_seed: system.world_seed,
    star: { ...system.star },
    planets: system.planets.map((planet) => ({ ...planet })),
  };
}

/**
 * 按 §4.3.1 解码一个 `universe_map` payload。
 *
 * 导出是因为这种严格性正是重点：测试会解码手工构造的 payload，
 * 每个都恰好有一处错误，而页面的客户端从不需要
 * 猜是哪条规则失败了。
 */
export function parseUniverseMapPage(value: unknown): UniverseMapPage {
  const page = requireRecord(value, 'universe_map page');

  const universeSeed = readDecimalText(page, 'universe_seed', 'universe_map');
  const generatorVersion = readCount(page, 'generator_version', 'universe_map');
  const datasetVersion = readCount(page, 'dataset_version', 'universe_map');
  const totals = parseTotals(page['totals'], 'universe_map.totals');

  const rawSystems = page['systems'];
  if (!Array.isArray(rawSystems)) {
    throw new UniverseDecodeError(
      `universe_map.systems must be an array, got ${describe(rawSystems)}`,
    );
  }

  const systems = rawSystems.map((entry, index) =>
    parseSystem(entry, `universe_map.systems[${index}]`),
  );

  // §4.3.1：每页的 system_index 递增且连续。在此处捕获它
  // 可让“无空缺、无重复”成为传输层的属性，页面便能
  // 直接追加页而不必重新推导。
  for (let index = 1; index < systems.length; index += 1) {
    const previous = systems[index - 1] as StarSystemRow;
    const current = systems[index] as StarSystemRow;
    if (current.system_index !== previous.system_index + 1) {
      throw new UniverseDecodeError(
        `universe_map.systems[${index}].system_index is ${current.system_index} after ${previous.system_index}: system_index must be ascending and contiguous (contract §4.3.1)`,
      );
    }
  }

  // §4.3.1：该字段是裸 Option，因此在 universe 末尾存在且为 null——
  // 包括最后一页恰好满页时。
  const nextCursor = readNullableCursor(page, 'next_cursor', 'universe_map');
  const truncatedPlanets = readCount(page, 'truncated_planets', 'universe_map');

  return {
    universe_seed: universeSeed,
    generator_version: generatorVersion,
    dataset_version: datasetVersion,
    totals,
    systems,
    next_cursor: nextCursor,
    truncated_planets: truncatedPlanets,
  };
}

function parseTotals(value: unknown, path: string): UniverseTotals {
  const record = requireRecord(value, path);
  return {
    systems: readCount(record, 'systems', path),
    planets: readCount(record, 'planets', path),
    full: readCount(record, 'full', path),
    reduced: readCount(record, 'reduced', path),
    aggregate: readCount(record, 'aggregate', path),
  };
}

function parseSystem(value: unknown, path: string): StarSystemRow {
  const record = requireRecord(value, path);
  const rawPlanets = record['planets'];
  if (!Array.isArray(rawPlanets)) {
    throw new UniverseDecodeError(`${path}.planets must be an array, got ${describe(rawPlanets)}`);
  }

  const planets = rawPlanets.map((entry, index) => parsePlanet(entry, `${path}.planets[${index}]`));

  // §4.3.1：行星按递增的 orbit_index 排列（条带依此顺序绘制）。
  for (let index = 1; index < planets.length; index += 1) {
    const previous = planets[index - 1] as PlanetRow;
    const current = planets[index] as PlanetRow;
    if (current.orbit_index <= previous.orbit_index) {
      throw new UniverseDecodeError(
        `${path}.planets[${index}].orbit_index is ${current.orbit_index} after ${previous.orbit_index}: planets must be in ascending orbit_index (contract §4.3.1)`,
      );
    }
  }

  return {
    system_index: readCount(record, 'system_index', path),
    world_seed: readDecimalText(record, 'world_seed', path),
    star: parseStar(record['star'], `${path}.star`),
    planets,
  };
}

function parseStar(value: unknown, path: string): StarRow {
  const record = requireRecord(value, path);
  const spectralClass = readString(record, 'spectral_class', path);
  if (!(SPECTRAL_CLASSES as readonly string[]).includes(spectralClass)) {
    throw new UniverseDecodeError(
      `${path}.spectral_class must be one of ${SPECTRAL_CLASSES.join('/')}, got "${spectralClass}"`,
    );
  }
  return {
    name: readString(record, 'name', path),
    spectral_class: spectralClass,
    luminosity_milli: readCount(record, 'luminosity_milli', path),
    age_gyr_milli: readCount(record, 'age_gyr_milli', path),
  };
}

function parsePlanet(value: unknown, path: string): PlanetRow {
  const record = requireRecord(value, path);
  const lod = readString(record, 'lod', path);
  if (!(PLANET_LODS as readonly string[]).includes(lod)) {
    throw new UniverseDecodeError(
      `${path}.lod must be one of ${PLANET_LODS.join('/')}, got "${lod}"`,
    );
  }
  const kind = readString(record, 'kind', path);
  if (!(PLANET_KINDS as readonly string[]).includes(kind)) {
    throw new UniverseDecodeError(
      `${path}.kind must be one of ${PLANET_KINDS.join('/')}, got "${kind}"`,
    );
  }

  return {
    planet_id: readNonEmptyText(record, 'planet_id', path),
    name: readString(record, 'name', path),
    orbit_index: readCount(record, 'orbit_index', path),
    lod,
    kind,
    // 决定：整数，完全按发送值保留。`Fixed` 的 Q20 原始值就是
    // wire 契约；在此处取整或除法将是 §4.3.2 禁止的
    // 有损转换。
    mean_temperature_milli_c: readExactInteger(record, 'mean_temperature_milli_c', path),
    mass_earth_milli: readCount(record, 'mass_earth_milli', path),
    has_life: readBoolean(record, 'has_life', path),
  };
}

/** 以十进制文本传输的 u64（§4.3.1）：写成 number 已经丢了位。 */
function readDecimalText(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be a u64 decimal string, got ${describe(raw)}`,
    );
  }
  return raw;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const raw = record[key];
  if (typeof raw !== 'string') {
    throw new UniverseDecodeError(`${path}.${key} must be a string, got ${describe(raw)}`);
  }
  return raw;
}

function readNonEmptyText(record: Record<string, unknown>, key: string, path: string): string {
  const raw = readString(record, key, path);
  if (raw.trim() === '') {
    throw new UniverseDecodeError(`${path}.${key} must be a non-empty id, got an empty string`);
  }
  return raw;
}

/** 非负整数字段（线上为 `u32`/`u8`，总是很小的数）。 */
function readCount(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0) {
    throw new UniverseDecodeError(
      `${path}.${key} must be a non-negative integer, got ${describe(raw)}`,
    );
  }
  return raw;
}

/**
 * 必须以精确整数到达的 `i64`（Q20 温度）。
 *
 * `Number.isSafeInteger` 拒绝 JS 无法精确持有的值，这正是
 * wire 上的 `i64` 可能在传输中被悄悄改变的唯一种情况。
 */
function readExactInteger(record: Record<string, unknown>, key: string, path: string): number {
  const raw = record[key];
  if (typeof raw !== 'number' || !Number.isSafeInteger(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be an exact integer (Fixed Q20 raw), got ${describe(raw)}`,
    );
  }
  return raw;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const raw = record[key];
  if (typeof raw !== 'boolean') {
    throw new UniverseDecodeError(`${path}.${key} must be a boolean, got ${describe(raw)}`);
  }
  return raw;
}

function readNullableCursor(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  if (!(key in record)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be present and null rather than omitted (contract §4.3.1: a plain Option)`,
    );
  }
  const raw = record[key];
  if (raw === null) {
    return null;
  }
  if (typeof raw !== 'string' || !/^s[1-9]\d*$/.test(raw)) {
    throw new UniverseDecodeError(
      `${path}.${key} must be null or "s<system_index>", got ${describe(raw)}`,
    );
  }
  return raw;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, unknown>;
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  const record = asRecord(value);
  if (record === null) {
    throw new UniverseDecodeError(`${what} must be an object, got ${describe(value)}`);
  }
  return record;
}

/** 把意外值渲染成简短安全的形式，用于解码错误消息。 */
function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (Array.isArray(value)) {
    return 'array';
  }
  return typeof value;
}