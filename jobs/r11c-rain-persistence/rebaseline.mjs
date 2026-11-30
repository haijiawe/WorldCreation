// 把 R11c1 六臂实测读数重钉到 tests/population/baseline.json。
// 本批只允许 state_hash 变化：Markov 链换掉了同 seed 的天气序列，但人口计数、地点、
// 粮食与运输逐位不变。band 与 tolerance 一个数都不动。
import { readFileSync, writeFileSync } from 'node:fs';

const baselinePath = 'tests/population/baseline.json';
const baseline = JSON.parse(readFileSync(baselinePath, 'utf8'));
const measuredDir = 'jobs/r11c-rain-persistence/measured';

const unchangedKeys = [
  'alive', 'births', 'deaths', 'locations', 'tick',
  'deaths_by_location', 'grain_by_location', 'transport',
];

for (const [name, arm] of Object.entries(baseline.arms)) {
  const measured = JSON.parse(readFileSync(`${measuredDir}/${name}.json`, 'utf8'));
  for (const key of unchangedKeys) {
    const before = JSON.stringify(arm[key]);
    const after = JSON.stringify(measured[key]);
    if (before !== after) {
      throw new Error(`${name}.${key} 变了：${before} -> ${after}；本批不应移动计数/粮食/运输`);
    }
  }
  arm.state_hash = measured.state_hash;
  console.log(name, arm.alive, arm.births, arm.deaths, arm.state_hash.slice(0, 8));
}

baseline.job = 'r11c-rain-persistence';
baseline.reason +=
  '\n\nR11c1（2026-11-28，默认日雨从逐日独立抓阄改为 256 天分块二态 Markov 链）：' +
  '`WET_TO_WET_PER_MILLE=743`、`DRY_TO_WET_PER_MILLE=333`，稳态湿润比例 564‰（Alptal 实测 565‰）。' +
  '湿日比例、平均连旱 3.0 天、平均湿段 3.9 天进入默认世界；雨量按 1..=21 mm 整毫米抽' +
  '（R11b 曾在微米区间抽，均值 10.5 mm；本批修正），' +
  '极端尾（P99 59.9 / 最大 160.4 mm）与季节分布仍未建模。六臂的 alive/births/deaths、locations/tick、' +
  'deaths_by_location、grain_by_location 与 transport 逐位不变；只有六条 state_hash 因天气序列变化而全换。' +
  '`tolerance` 与各臂 `bands` 一个数未改，只把哈希锚点重钉到这次运行产生的值。仍判 D2，不是 D3。';

writeFileSync(baselinePath, JSON.stringify(baseline, null, 2) + '\n');
console.log('wrote', baselinePath);
