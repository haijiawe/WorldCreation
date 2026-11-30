// 跑 Rust 侧季节 / 持续测试，把 --nocapture 读数落成 JSON 证据。
// 用法：node jobs/r11c2-rain-seasonality/measure_seasonality.mjs
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';

const env = { ...process.env, NO_COLOR: '1' };
const run = (test) =>
  execFileSync('cargo', ['test', '-p', 'world-sim', '--test', test, '--', '--nocapture'], {
    encoding: 'utf8',
    env,
    stdio: ['ignore', 'pipe', 'pipe'],
  });

const seasonText = run('rain_seasonality');
const persistenceText = run('rain_persistence');

const parseRows = (text, prefix) => {
  const rows = [];
  for (const line of text.split(/\r?\n/)) {
    const match = line.match(new RegExp(`^${prefix} (\\d+) model ([\\d.]+) observed ([\\d.]+)`));
    if (match) {
      rows.push({
        month: Number(match[1]),
        model_wet_fraction: Number(match[2]),
        observed_wet_fraction: Number(match[3]),
      });
    }
  }
  return rows;
};

const monthly365 = parseRows(seasonText, 'month');
const monthly360 = parseRows(seasonText, '360-day month');

const empiricalLine = seasonText
  .split(/\r?\n/)
  .find((line) => line.startsWith('湿润日 ') && line.includes('P99'));
const empirical = empiricalLine
  ? {
      wet_days: Number(empiricalLine.match(/湿润日 ([\d,]+) 天/)[1].replaceAll(',', '')),
      mean_wet_mm: Number(empiricalLine.match(/日均 ([\d.]+) mm/)[1]),
      p99_mm: Number(empiricalLine.match(/P99 ([\d.]+) mm/)[1]),
      max_mm: Number(empiricalLine.match(/最大 (\d+) mm/)[1]),
      annual_mm: Number(empiricalLine.match(/年雨 ([\d.]+) mm/)[1]),
    }
  : null;

const persistenceLine = persistenceText
  .split(/\r?\n/)
  .find((line) => line.startsWith('湿日 ') && line.includes('平均连旱'));
const persistence = persistenceLine
  ? {
      wet_fraction: Number(persistenceLine.match(/^湿日 ([\d.]+)/)[1]),
      mean_dry_days: Number(persistenceLine.match(/平均连旱 ([\d.]+) 天/)[1]),
      mean_wet_days: Number(persistenceLine.match(/平均湿段 ([\d.]+) 天/)[1]),
      max_dry_days: Number(persistenceLine.match(/最大连旱 (\d+) 天/)[1]),
      annual_mm: Number(persistenceLine.match(/年雨 ([\d.]+) mm/)[1]),
      mean_wet_mm: Number(persistenceLine.match(/湿润日均 ([\d.]+) mm/)[1]),
    }
  : null;

if (monthly365.length !== 12) throw new Error('没有解析到 12 个月的 365 天读数');
if (monthly360.length !== 12) throw new Error('没有解析到 12 个月的 360 天读数');
if (!empirical) throw new Error('没有解析到经验强度读数');
if (!persistence) throw new Error('没有解析到持续读数');

const maxDeviation = (rows) =>
  Math.max(...rows.map((row) => Math.abs(row.model_wet_fraction - row.observed_wet_fraction)));

writeFileSync(
  'jobs/r11c2-rain-seasonality/measured/seasonality.json',
  `${JSON.stringify(
    {
      job: 'r11c2-rain-seasonality',
      measured_on: '2026-11-28',
      commands: [
        'cargo test -p world-sim --test rain_seasonality -- --nocapture',
        'cargo test -p world-sim --test rain_persistence -- --nocapture',
      ],
      data: 'crates/world-sim/tests/data/alptal_daily_stats.json',
      monthly_365: monthly365,
      monthly_360: monthly360,
      monthly_365_max_abs_deviation_pp: Number((maxDeviation(monthly365) * 100).toFixed(3)),
      monthly_360_max_abs_deviation_pp: Number((maxDeviation(monthly360) * 100).toFixed(3)),
      empirical,
      persistence,
    },
    null,
    2,
  )}\n`,
);
console.log('wrote jobs/r11c2-rain-seasonality/measured/seasonality.json');
