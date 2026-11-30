// 把六臂实测读数重钉到 tests/population/baseline.json。
// 只改实测字段（alive/births/deaths/locations/tick/state_hash/deaths_by_location/
// grain_by_location/transport）与顶层 reason/job；band 与 tolerance 一个数都不动。
import { readFileSync, writeFileSync } from 'node:fs';

const baselinePath = 'tests/population/baseline.json';
const baseline = JSON.parse(readFileSync(baselinePath, 'utf8'));
const measuredDir = 'jobs/r11b-rain-calibration/measured';

const measuredKeys = [
  'alive', 'births', 'deaths', 'locations', 'tick', 'state_hash',
  'deaths_by_location', 'grain_by_location', 'transport',
];

for (const [name, arm] of Object.entries(baseline.arms)) {
  const measured = JSON.parse(readFileSync(`${measuredDir}/${name}.json`, 'utf8'));
  for (const key of measuredKeys) {
    if (measured[key] === undefined) throw new Error(`${name}.json 缺字段 ${key}`);
    arm[key] = measured[key];
  }
  console.log(name, arm.alive, arm.births, arm.deaths, arm.state_hash.slice(0, 8));
}

baseline.job = 'r11b-rain-calibration';
baseline.reason +=
  '\n\nR11b（2026-11-28，默认日雨按 Alptal 48 年日序列重标）：`RAIN_CHANCE_PER_MILLE` 350 → 572，' +
  '`MAX_DAILY_RAIN_UM` 40,000 → 21,000 μm。模型年降水 2,296.6 mm（Alptal 实测 2,297.73，−0.05%），' +
  '湿润日 57.2%（实测 56.49%，+0.71pp）。六臂的 alive/births/deaths、locations/tick、' +
  'deaths_by_location 与 transport 逐位不变；六条 state_hash 全换（`hydro` 段逐格含水量与产流变了），' +
  '`grain_by_location` 有少量移动（最大单点 −30 g，全部落在 `max(5–16%, 40 g)` 带内）。' +
  '`tolerance` 与各臂 `bands` 一个数未改，只把锚点重钉到这次运行产生的值。' +
  '这不是 D3：逐日独立抓阄 + 1..21 mm 均匀雨量覆盖不了真实 P99 59.9 mm / 最大 160.4 mm 的尾部，' +
  '也没有湿干持续性；这些缺口写在 `docs/13` §R11b 与 `crates/world-sim/CALIBRATION.md`。';

writeFileSync(baselinePath, JSON.stringify(baseline, null, 2) + '\n');
console.log('wrote', baselinePath);
