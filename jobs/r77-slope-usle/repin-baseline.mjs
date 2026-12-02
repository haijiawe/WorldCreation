// R77 六臂重钉：坡度接进 USLE 后，耕地地力与粮食锚点移动，六条 state_hash 全换。
//
// 这不是只换字节：`farming_system` 从固定 LS=0.3 改为读 R76 的 `Region` 派生坡度，
// 同一气候的陡坡地块收成更低、缓坡更高，市场 GRAIN 因而小幅上移。人口计数没有动：
// `trade_off` 仍是 752 存活 / 248 死，其余五臂 1,000 存活 / 0 死；逐地点死亡也未动。
// band 一个字都不动，只把锚点移到这次运行产生的位置。
//
// 读数来自 `jobs/r77-slope-usle/measured-arms.json`（`Baseline::measure` 的完整报告）。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const measured = JSON.parse(
  readFileSync("jobs/r77-slope-usle/measured-arms.json", "utf8"),
);

const report = {};
for (const entry of measured) {
  report[entry.arm] = entry.report;
}

for (const [arm, reading] of Object.entries(report)) {
  const target = baseline.arms[arm];
  target.alive = reading.alive;
  target.births = reading.births;
  target.deaths = reading.deaths;
  target.deaths_by_location = reading.deaths_by_location;
  target.grain_by_location = reading.grain_by_location;
  target.transport = reading.transport;
  target.state_hash = reading.state_hash;
}

baseline.job = "r77-slope-usle";

const reasonMarker = "\n\nR77（2026-12-01，坡度接入 USLE 重钉）";
const reasonSuffix =
  reasonMarker +
  "：`farming_system` 的耕地地力从固定 `LS=0.3` 改为读 R76 的 `Region` 派生坡度，" +
  "按 USLE 的 `LS=(100/22.13)^0.5·(65.41 sin²θ+4.56 sinθ+0.065)` 计算；默认 7 区 " +
  "`ls_bp` 为 1,401–5,775、耕地地力 0–8,745 bp。六臂仍是 1,000 beings / 1,000 ticks：" +
  "`trade_off` 752/0/248，其余五臂 1,000/0/0，逐地点死亡与全部 band 未动；" +
  "`grain_by_location` 小幅上移（`trade_off` 雨林 site 1 35,172→35,287 g、季风 site 1 " +
  "12,919→13,074 g，`trade_on` 雨林 site 1 13,130→13,245 g），六条 `state_hash` 全换。" +
  "没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR77 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `Baseline::measure` 在 schema 38 的同一 build 上重测（完整读数在 " +
  "`jobs/r77-slope-usle/measured-arms.json`，`just test-population` 的改前原始输出在 " +
  "`jobs/r77-slope-usle/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r77-slope-usle/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync(
  "jobs/r77-slope-usle/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log(`repinned ${Object.keys(report).length} arms`);
