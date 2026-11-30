// 对比 R11c3 六臂读数与 tests/population/baseline.json。
// 本批预期：1,000 tick 内长旱尾未触发，计数、地点、粮食、运输与 state_hash 逐位不变；
// 若这里报差异，先查是不是 census 没重编或天气真的移动，不直接改基线。
import { readFileSync } from 'node:fs';

const baseline = JSON.parse(readFileSync('tests/population/baseline.json', 'utf8'));
const measuredDir = 'jobs/r11c3-drought-tail/measured';

const keys = [
  'alive', 'births', 'deaths', 'locations', 'tick',
  'deaths_by_location', 'grain_by_location', 'transport', 'state_hash',
];
let failures = 0;
for (const [name, arm] of Object.entries(baseline.arms)) {
  const measured = JSON.parse(readFileSync(`${measuredDir}/${name}.json`, 'utf8'));
  for (const key of keys) {
    const before = JSON.stringify(arm[key]);
    const after = JSON.stringify(measured[key]);
    if (before !== after) {
      failures += 1;
      console.error(`${name}.${key} 变了：${before} -> ${after}`);
    }
  }
}

if (failures > 0) {
  throw new Error(`六臂有 ${failures} 个字段移动；不要直接重钉`);
}
console.log('六臂 6/6 与 baseline 逐位相同（含 state_hash），未触发 36 天尾');
