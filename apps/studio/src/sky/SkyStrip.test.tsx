/**
 * 「此刻的天空」条的面板测试（R37）。
 *
 * 重心在于把四件事分开讲清楚：公历时刻、节气/月相、每座城市的日照，
 * 以及「没有城市」「读数失败」两种不属于前者的状态。任何一者被
 * 折叠进另一者，界面都会说出关于天空的假话。
 */
import { render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { CitySkyRow, SkyViewDto } from '@worldcreation/contracts';

import { SkyStrip, formatDayLength, formatMinuteOfDay, formatTermDistance, formatWeekday } from './SkyStrip';
import { createStubSkyClient, decodeSkyView, SkyViewDecodeError, type SkyClient } from './client';

const WORLD_ID = 'world-sky-0001';

function city(overrides: Partial<CitySkyRow> = {}): CitySkyRow {
  return {
    id: 'c1',
    name: '城一',
    region: 'r1',
    reference_city: '马瑙斯',
    country_code: 'BR',
    tz_minutes: -240,
    latitude_deg: -3.1,
    longitude_deg: -60.02,
    polar: 'normal',
    sunrise_minute: 355,
    sunset_minute: 1092,
    solar_noon_minute: 723,
    day_length_minutes: 737,
    note: null,
    ...overrides,
  };
}

function skyView(overrides: Partial<SkyViewDto> = {}): SkyViewDto {
  return {
    world_id: WORLD_ID,
    tick: '0',
    revision: '1',
    civil_time: '1978-01-01 00:00:00',
    civil_date: '1978-01-01',
    civil_weekday: 7,
    tz_minutes: 480,
    solar_term: {
      index: 21,
      name: '冬至',
      lambda_deg: 270,
      entered_minutes_ago: 14442,
      minutes_to_next: 21438,
      next_lambda_deg: 285,
    },
    moon: {
      age_days_milli: 22000,
      fraction_permille: 740,
      illumination_permille: 530,
      name: '蛾眉月',
    },
    cities: [city()],
    ...overrides,
  };
}

function renderStrip(options: {
  readonly view?: SkyViewDto;
  readonly error?: unknown;
  readonly tick?: string | null;
} = {}) {
  const client: SkyClient = createStubSkyClient({
    view: options.view ?? skyView(),
    error: options.error,
  });
  const view = vi.spyOn(client, 'view');
  const tick = options.tick === undefined ? '0' : options.tick;
  render(<SkyStrip client={client} worldId={WORLD_ID} tick={tick} />);
  return { view };
}

describe('SkyStrip', () => {
  it('renders the civil time, term, moon and the first city daylight', async () => {
    renderStrip();

    const civil = await screen.findByTestId('sky-strip-civil');
    expect(civil.textContent).toContain('1978-01-01 00:00:00');
    expect(civil.textContent).toContain('周日');

    const term = screen.getByTestId('sky-strip-term');
    expect(term.textContent).toContain('冬至');
    expect(term.textContent).toContain('前交节');

    const moon = screen.getByTestId('sky-strip-moon');
    expect(moon.textContent).toContain('蛾眉月');
    expect(moon.textContent).toContain('53.0%');

    const cities = screen.getByTestId('sky-strip-cities');
    expect(cities.textContent).toContain('马瑙斯');
    expect(cities.textContent).toContain('日出 05:55');
    expect(cities.textContent).toContain('日落 18:12');
    expect(cities.textContent).toContain('昼长 12 小时 17 分');
  });

  it('says the world has no moon instead of inventing a phase', async () => {
    renderStrip({ view: skyView({ moon: null }) });

    const moon = await screen.findByTestId('sky-strip-moon');
    expect(moon.textContent).toContain('这个世界没有月亮');
    expect(moon.textContent).not.toContain('照亮');
  });

  it('marks polar night without inventing a sunrise', async () => {
    renderStrip({
      view: skyView({
        cities: [
          city({
            id: 'c2',
            name: '极夜城',
            reference_city: '诺里尔斯克',
            polar: 'polar_night',
            sunrise_minute: null,
            sunset_minute: null,
            day_length_minutes: null,
            solar_noon_minute: 726,
          }),
        ],
      }),
    });

    const cities = await screen.findByTestId('sky-strip-cities');
    expect(cities.textContent).toContain('极夜');
    expect(cities.textContent).not.toContain('日出');
    expect(cities.textContent).toContain('正午 12:06');
  });

  it('shows an explicit empty state when the world has no cities', async () => {
    renderStrip({ view: skyView({ cities: [] }) });
    expect(await screen.findByTestId('sky-strip-empty')).toBeDefined();
  });

  it('surfaces a failed read instead of an empty sky', async () => {
    renderStrip({ error: new Error('worker stopped') });
    const error = await screen.findByTestId('sky-strip-error');
    expect(error.textContent).toContain('worker stopped');
  });

  it('waits for the overview tick before asking the host', async () => {
    const { view } = renderStrip({ tick: null });
    expect(await screen.findByTestId('sky-strip-loading')).toBeDefined();
    expect(view).not.toHaveBeenCalled();
  });

  it('re-reads when the tick advances', async () => {
    const client = createStubSkyClient({ view: skyView() });
    const view = vi.spyOn(client, 'view');
    const { rerender } = render(<SkyStrip client={client} worldId={WORLD_ID} tick="0" />);
    await waitFor(() => expect(view).toHaveBeenCalledTimes(1));

    rerender(<SkyStrip client={client} worldId={WORLD_ID} tick="24" />);
    await waitFor(() => expect(view).toHaveBeenCalledTimes(2));
  });
});

describe('sky formatting', () => {
  it('folds minutes into a single day', () => {
    expect(formatMinuteOfDay(0)).toBe('00:00');
    expect(formatMinuteOfDay(355)).toBe('05:55');
    expect(formatMinuteOfDay(-60)).toBe('23:00');
    expect(formatMinuteOfDay(1440 + 5)).toBe('00:05');
  });

  it('writes day length as hours and minutes', () => {
    expect(formatDayLength(737)).toBe('12 小时 17 分');
    expect(formatDayLength(60)).toBe('1 小时');
    expect(formatDayLength(42)).toBe('42 分');
  });

  it('scales term distance past a day', () => {
    expect(formatTermDistance(45)).toBe('45 分钟');
    expect(formatTermDistance(150)).toBe('2 小时 30 分');
    expect(formatTermDistance(21438)).toBe('14 天 21 小时');
  });

  it('never guesses a weekday', () => {
    expect(formatWeekday(7)).toBe('周日');
    expect(formatWeekday(null)).toBe('星期未知');
    expect(formatWeekday(9)).toBe('星期未知');
  });
});

describe('decodeSkyView', () => {
  it('rejects an answer for another world', () => {
    expect(() => decodeSkyView(skyView({ world_id: 'other' }), WORLD_ID)).toThrow(
      SkyViewDecodeError,
    );
  });

  it('accepts a world without a moon', () => {
    expect(decodeSkyView(skyView({ moon: null }), WORLD_ID).moon).toBeNull();
  });

  it('rejects a missing city field instead of defaulting it', () => {
    const broken = skyView();
    const row = { ...broken.cities[0] } as Record<string, unknown>;
    delete row.polar;
    expect(() =>
      decodeSkyView({ ...broken, cities: [row] }, WORLD_ID),
    ).toThrow(SkyViewDecodeError);
  });
});
