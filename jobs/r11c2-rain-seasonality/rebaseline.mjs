// 把 R11c2 六臂实测读数重钉到 tests/population/baseline.json。
// 本批只允许 state_hash 变化：Markov 链换掉了同 seed 的天气序列，但人口计数、地点、
// 粮食与运输逐位不变。band 与 tolerance 一个数都不动。
import { readFileSync, writeFileSync } from 'node:fs';

const baselinePath = 'tests/population/baseline.json';
const baseline = JSON.parse(readFileSync(baselinePath, 'utf8'));
const measuredDir = 'jobs/r11c2-rain-seasonality/measured';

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

baseline.job = 'r11c2-rain-seasonality';
baseline.reason +=
  '\n\nR11c2（2026-11-28，默认日雨加月度转移与 Alptal 湿润日经验强度分布）：' +
  '逐月湿日 48.59–67.86% 与 Alptal 实测对齐（月度初始/转移来自同一条 1978–2025 日序列），' +
  '湿润日雨量按 1 mm 直方图抽，P99 60 mm、最大 160 mm 桶进入默认世界；' +
  'R11c1 的 256 天分块与块内 Markov 结构保留，只是转移参数按月变化。六臂的 alive/births/deaths、locations/tick、' +
  'deaths_by_location、grain_by_location 与 transport 逐位不变；只有六条 state_hash 因天气序列变化而全换。' +
  '`tolerance` 与各臂 `bands` 一个数未改，只把哈希锚点重钉到这次运行产生的值。仍判 D2，不是 D3。';

writeFileSync(baselinePath, JSON.stringify(baseline, null, 2) + '\n');
console.log('wrote', baselinePath);
