/**
 * 宿主命令 `sky_view` 的传输接缝（R37）。
 *
 * 它读的不是世界状态，也不是事件日志，而是**同一份状态的现实投影**：公历时刻、
 * 节气、月相，以及每座参照城市的日出/正午/日落。因此它有自己的五态，失败不拖垮
 * 其他面板。
 *
 * 两个 wire 细节与 `state/client.ts` 同源：
 *
 * 1. `#[tauri::command(rename_all = "snake_case")]` 意味着 webview 必须发送
 *    `world_id` 而不是 `worldId`。
 * 2. `tick` / `revision` 是十进制字符串（u64 会越过 2^53），从不解析成 number。
 *
 * 解码比 `state/client.ts` 轻，是因为这一条的形状是闭合的：没有 untagged 联合体，
 * 也没有按层变化的 body。但它仍然逐字段校验——把「宿主没给」读成 `null`
 * 会让界面安静地印出一句关于天空的假话。
 */
import { invoke } from '@tauri-apps/api/core';

import { ErrorCode } from '@worldcreation/contracts';
import type { CitySkyRow, SkyMoonRow, SkyTermRow, SkyViewDto } from '@worldcreation/contracts';

/** 命令名，导出以便测试针对同一个常量断言。 */
export const SKY_VIEW_COMMAND = 'sky_view';

/** 可注入的 transport；每个功能一个方法（与其他面板同形）。 */
export interface SkyClient {
  view(worldId: string): Promise<SkyViewDto>;
}

/** 宿主拒绝了该命令；携带稳定错误码。 */
export class SkyViewError extends Error {
  readonly code: string | null;

  constructor(message: string, options: { readonly code?: string } = {}) {
    super(message);
    this.name = 'SkyViewError';
    this.code = options.code ?? null;
  }
}

/** 宿主有回答，但不是本应用编译时依赖的形状。 */
export class SkyViewDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'SkyViewDecodeError';
  }
}

/** 空 world_id 的本地拒绝理由；与宿主同一句话，省掉一次注定失败的往返。 */
export const MISSING_WORLD_ID_REASON =
  'missing world_id; the request must name the world to project';

/**
 * 真实客户端：`invoke` 只出现在此处，本功能中别无他处。
 */
export function createTauriSkyClient(): SkyClient {
  return {
    async view(worldId: string): Promise<SkyViewDto> {
      const trimmed = worldId.trim();
      if (trimmed.length === 0) {
        throw new SkyViewError('读取天空投影需要 world_id：没有绑定世界时不要调用该命令。', {
          code: ErrorCode.InvalidArgument,
        });
      }
      const raw = await invoke<unknown>(SKY_VIEW_COMMAND, { world_id: trimmed });
      return decodeSkyView(raw, trimmed);
    },
  };
}

/** 供测试与 story 使用的内存客户端。 */
export function createStubSkyClient(data: {
  readonly view?: SkyViewDto | unknown;
  readonly error?: unknown;
  readonly onView?: (worldId: string) => void;
} = {}): SkyClient {
  return {
    async view(worldId: string): Promise<SkyViewDto> {
      const trimmed = worldId.trim();
      if (trimmed.length === 0) {
        throw new SkyViewError('读取天空投影需要 world_id：没有绑定世界时不要调用该命令。', {
          code: ErrorCode.InvalidArgument,
        });
      }
      data.onView?.(trimmed);
      if (data.error !== undefined) {
        throw data.error;
      }
      return decodeSkyView(data.view, trimmed);
    },
  };
}

/**
 * 按编译期契约校验原始宿主应答。
 *
 * `expectedWorldId` 是请求里发出的那个世界：答案必须回同一个，否则面板会拿
 * 另一个世界的天空配这个世界的标题。
 */
export function decodeSkyView(value: unknown, expectedWorldId: string): SkyViewDto {
  const record = requireRecord(value, SKY_VIEW_COMMAND);
  const worldId = requireString(record, 'world_id', SKY_VIEW_COMMAND);
  if (worldId !== expectedWorldId) {
    throw new SkyViewDecodeError(
      `host 返回的 world_id 是 ${describe(worldId)}，请求的是 ${describe(expectedWorldId)}。`,
    );
  }

  const tick = requireDecimal(record, 'tick', SKY_VIEW_COMMAND);
  const revision = requireDecimal(record, 'revision', SKY_VIEW_COMMAND);
  const civilTime = requireString(record, 'civil_time', SKY_VIEW_COMMAND);
  const civilDate = requireString(record, 'civil_date', SKY_VIEW_COMMAND);
  const civilWeekday = requireNullableInteger(record, 'civil_weekday', SKY_VIEW_COMMAND);
  const tzMinutes = requireInteger(record, 'tz_minutes', SKY_VIEW_COMMAND);
  const solarTerm = decodeTerm(record.solar_term, `${SKY_VIEW_COMMAND}.solar_term`);
  // `null` 是合法答案：这个世界没有月亮（R38）。缺字段仍然拒绝——那是宿主没说清。
  const moon = record.moon === null ? null : decodeMoon(record.moon, `${SKY_VIEW_COMMAND}.moon`);
  const cities = requireArray(record, 'cities', SKY_VIEW_COMMAND).map((row, index) =>
    decodeCity(row, `${SKY_VIEW_COMMAND}.cities[${index}]`),
  );

  return {
    world_id: worldId,
    tick,
    revision,
    civil_time: civilTime,
    civil_date: civilDate,
    civil_weekday: civilWeekday,
    tz_minutes: tzMinutes,
    solar_term: solarTerm,
    moon,
    cities,
  };
}

function decodeTerm(value: unknown, where: string): SkyTermRow {
  const row = requireRecord(value, where);
  return {
    index: requireInteger(row, 'index', where),
    name: requireString(row, 'name', where),
    lambda_deg: requireInteger(row, 'lambda_deg', where),
    entered_minutes_ago: requireInteger(row, 'entered_minutes_ago', where),
    minutes_to_next: requireInteger(row, 'minutes_to_next', where),
    next_lambda_deg: requireInteger(row, 'next_lambda_deg', where),
  };
}

function decodeMoon(value: unknown, where: string): SkyMoonRow {
  const row = requireRecord(value, where);
  return {
    age_days_milli: requireInteger(row, 'age_days_milli', where),
    fraction_permille: requireInteger(row, 'fraction_permille', where),
    illumination_permille: requireInteger(row, 'illumination_permille', where),
    name: requireString(row, 'name', where),
  };
}

function decodeCity(value: unknown, where: string): CitySkyRow {
  const row = requireRecord(value, where);
  return {
    id: requireString(row, 'id', where),
    name: requireString(row, 'name', where),
    region: requireString(row, 'region', where),
    reference_city: requireNullableString(row, 'reference_city', where),
    country_code: requireNullableString(row, 'country_code', where),
    tz_minutes: requireInteger(row, 'tz_minutes', where),
    latitude_deg: requireNullableNumber(row, 'latitude_deg', where),
    longitude_deg: requireNullableNumber(row, 'longitude_deg', where),
    polar: requireString(row, 'polar', where),
    sunrise_minute: requireNullableInteger(row, 'sunrise_minute', where),
    sunset_minute: requireNullableInteger(row, 'sunset_minute', where),
    solar_noon_minute: requireNullableInteger(row, 'solar_noon_minute', where),
    day_length_minutes: requireNullableInteger(row, 'day_length_minutes', where),
    note: requireNullableString(row, 'note', where),
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function requireRecord(value: unknown, where: string): Record<string, unknown> {
  if (!isRecord(value)) {
    throw new SkyViewDecodeError(`${where} 应该是对象，收到 ${describe(value)}。`);
  }
  return value;
}

function requireArray(
  record: Record<string, unknown>,
  field: string,
  where: string,
): readonly unknown[] {
  const value = record[field];
  if (!Array.isArray(value)) {
    throw new SkyViewDecodeError(`${where}.${field} 应该是数组，收到 ${describe(value)}。`);
  }
  return value;
}

function requireString(record: Record<string, unknown>, field: string, where: string): string {
  const value = record[field];
  if (typeof value !== 'string') {
    throw new SkyViewDecodeError(`${where}.${field} 应该是字符串，收到 ${describe(value)}。`);
  }
  return value;
}

function requireNullableString(
  record: Record<string, unknown>,
  field: string,
  where: string,
): string | null {
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new SkyViewDecodeError(
      `${where}.${field} 应该是字符串或 null，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function requireDecimal(record: Record<string, unknown>, field: string, where: string): string {
  const value = record[field];
  if (typeof value !== 'string' || !/^[0-9]+$/.test(value)) {
    throw new SkyViewDecodeError(
      `${where}.${field} 应该是十进制字符串，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function requireInteger(record: Record<string, unknown>, field: string, where: string): number {
  const value = record[field];
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) {
    throw new SkyViewDecodeError(`${where}.${field} 应该是整数，收到 ${describe(value)}。`);
  }
  return value;
}

function requireNullableInteger(
  record: Record<string, unknown>,
  field: string,
  where: string,
): number | null {
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) {
    throw new SkyViewDecodeError(
      `${where}.${field} 应该是整数或 null，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function requireNullableNumber(
  record: Record<string, unknown>,
  field: string,
  where: string,
): number | null {
  const value = record[field];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    throw new SkyViewDecodeError(
      `${where}.${field} 应该是数字或 null，收到 ${describe(value)}。`,
    );
  }
  return value;
}

function describe(value: unknown): string {
  if (value === null) return 'null';
  if (value === undefined) return 'undefined';
  if (typeof value === 'string') return JSON.stringify(value);
  if (typeof value === 'object') return Array.isArray(value) ? 'array' : 'object';
  return String(value);
}
