/**
 * 「此刻的天空」条（R37）。
 *
 * 一块只读的常驻信息条，挂在世界条**内部**（`WorldBar` 的 `skySlot`）：公历日期时刻、
 * 星期、节气、月相，以及每座参照城市的日出/正午/日落。它是**世界条日历的补充**而不是
 * 替代——世界条显示的是世界历（第 N 年第 D 天），这里显示同一 tick 的现实公历投影。
 *
 * 五种状态与其他面板同规矩：加载 / 空（这个还没有城市）/ 就绪 / 错误 / 刷新。
 * 没有背压态：这条读取不排队、不推进时钟，一次一条。
 */
import { useEffect, useState } from 'react';

import type { CitySkyRow, SkyViewDto } from '@worldcreation/contracts';

import { SkyViewError, type SkyClient } from './client';
import './sky.css';

/** 面板状态：这一条读的是同一 tick 的投影，所以「空」只意味着没有城市。 */
export type SkyStripState =
  | { readonly status: 'loading' }
  | { readonly status: 'empty' }
  | { readonly status: 'ready'; readonly view: SkyViewDto }
  | { readonly status: 'error'; readonly message: string };

export interface SkyStripProps {
  readonly client: SkyClient;
  /** 当前世界；切换世界会重建整棵子树（`WorldPage` 的 `key`），这里不做缓存。 */
  readonly worldId: string;
  /**
   * 世界条读到的 tick；`null` 表示概览还没读回来。
   *
   * tick 变化就重取一次——这条读取很便宜（一次会话内读），而且节气/日照本来就是
   * 随 tick 变的。面板不自己轮询：没有推进就没有新天空。
   */
  readonly tick: string | null;
}

const WEEKDAYS: readonly string[] = ['周一', '周二', '周三', '周四', '周五', '周六', '周日'];

const POLAR_LABELS: Record<string, string> = {
  polar_day: '极昼',
  polar_night: '极夜',
  unknown: '无日照',
};

/** 把当地分钟折成 `HH:MM`；可跨日（负值或 ≥1440 都折回一天之内）。 */
export function formatMinuteOfDay(minute: number): string {
  const wrapped = ((minute % 1440) + 1440) % 1440;
  const hour = Math.floor(wrapped / 60);
  const minutePart = wrapped % 60;
  return `${String(hour).padStart(2, '0')}:${String(minutePart).padStart(2, '0')}`;
}

/** 昼长：`12 小时 17 分`；不足一小时只写分钟。 */
export function formatDayLength(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) {
    return `${rest} 分`;
  }
  return rest === 0 ? `${hours} 小时` : `${hours} 小时 ${rest} 分`;
}

/** 交节距离：一天以内写分钟，超过写天与小时。 */
export function formatTermDistance(minutes: number): string {
  const abs = Math.abs(minutes);
  if (abs < 60) {
    return `${abs} 分钟`;
  }
  if (abs < 1440) {
    const hours = Math.floor(abs / 60);
    const rest = abs % 60;
    return rest === 0 ? `${hours} 小时` : `${hours} 小时 ${rest} 分`;
  }
  const days = Math.floor(abs / 1440);
  const hours = Math.floor((abs % 1440) / 60);
  return hours === 0 ? `${days} 天` : `${days} 天 ${hours} 小时`;
}

/** ISO 星期（1..7）→ 中文；缺失时说明「星期未知」而不是猜一个。 */
export function formatWeekday(iso: number | null): string {
  if (iso === null || iso < 1 || iso > 7) {
    return '星期未知';
  }
  return WEEKDAYS[iso - 1] ?? '星期未知';
}

/** 照亮比例：千分比 → 一位小数的百分比。 */
export function formatIllumination(permille: number): string {
  return `${(permille / 10).toFixed(1)}%`;
}

/** 一座城市的一行日照文案；极昼/极夜/无参照各有各的说法。 */
export function describeCityDaylight(city: CitySkyRow): string {
  if (city.polar !== 'normal') {
    return POLAR_LABELS[city.polar] ?? city.note ?? '日照未知';
  }
  const { sunrise_minute: sunrise, sunset_minute: sunset, day_length_minutes: length } = city;
  if (sunrise === null || sunset === null || length === null) {
    return city.note ?? '日照未知';
  }
  return `日出 ${formatMinuteOfDay(sunrise)} · 日落 ${formatMinuteOfDay(sunset)} · 昼长 ${formatDayLength(length)}`;
}

function describeError(error: unknown): string {
  if (error instanceof SkyViewError) {
    return error.code === null ? error.message : `${error.message}（${error.code}）`;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return String(error);
}

export function SkyStrip({ client, worldId, tick }: SkyStripProps) {
  const [state, setState] = useState<SkyStripState>({ status: 'loading' });

  useEffect(() => {
    if (tick === null) {
      setState({ status: 'loading' });
      return undefined;
    }
    let cancelled = false;
    setState({ status: 'loading' });
    client.view(worldId).then(
      (view) => {
        if (cancelled) {
          return;
        }
        setState(view.cities.length === 0 ? { status: 'empty' } : { status: 'ready', view });
      },
      (error: unknown) => {
        if (cancelled) {
          return;
        }
        setState({ status: 'error', message: describeError(error) });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [client, worldId, tick]);

  return (
    <section
      className="sky-strip"
      data-testid="sky-strip"
      data-state={state.status}
      aria-label="此刻的天空"
    >
      <h2 className="sky-strip__title">此刻的天空</h2>
      {state.status === 'loading' ? (
        <p className="sky-strip__note" data-testid="sky-strip-loading">
          正在读取公历、节气与日照…
        </p>
      ) : null}
      {state.status === 'empty' ? (
        <p className="sky-strip__note" data-testid="sky-strip-empty">
          这个世界还没有城市，因此没有可显示的当地日照。
        </p>
      ) : null}
      {state.status === 'error' ? (
        <p className="sky-strip__error" role="alert" data-testid="sky-strip-error">
          天空投影读不出来：{state.message}
        </p>
      ) : null}
      {state.status === 'ready' ? <SkyStripBody view={state.view} /> : null}
    </section>
  );
}

function SkyStripBody({ view }: { readonly view: SkyViewDto }) {
  return (
    <>
      <dl className="sky-strip__facts">
        <div className="sky-strip__fact" data-testid="sky-strip-civil">
          <dt>公历</dt>
          <dd>
            <time dateTime={view.civil_time}>{view.civil_time}</time>
            <span className="sky-strip__muted"> · {formatWeekday(view.civil_weekday)}</span>
          </dd>
        </div>
        <div className="sky-strip__fact" data-testid="sky-strip-term">
          <dt>节气</dt>
          <dd>
            {view.solar_term.name}
            <span className="sky-strip__muted">
              （{formatTermDistance(view.solar_term.entered_minutes_ago)}前交节，距下一节{' '}
              {formatTermDistance(view.solar_term.minutes_to_next)}）
            </span>
          </dd>
        </div>
        <div className="sky-strip__fact" data-testid="sky-strip-moon">
          <dt>月相</dt>
          <dd>
            {view.moon === null ? (
              <span className="sky-strip__muted">这个世界没有月亮</span>
            ) : (
              <>
                {view.moon.name}
                <span className="sky-strip__muted">
                  {' '}
                  · 照亮 {formatIllumination(view.moon.illumination_permille)}
                </span>
              </>
            )}
          </dd>
        </div>
      </dl>
      <ul className="sky-strip__cities" data-testid="sky-strip-cities">
        {view.cities.map((city) => (
          <li
            key={city.id}
            className="sky-strip__city"
            data-polar={city.polar}
            title={city.note ?? undefined}
          >
            <span className="sky-strip__city-name">{city.reference_city ?? city.name}</span>
            <span className="sky-strip__city-daylight">{describeCityDaylight(city)}</span>
            {city.solar_noon_minute === null ? null : (
              <span className="sky-strip__muted">
                正午 {formatMinuteOfDay(city.solar_noon_minute)}
              </span>
            )}
          </li>
        ))}
      </ul>
    </>
  );
}
