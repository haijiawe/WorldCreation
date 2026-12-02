// R78 六臂重钉：schema 39 追加 `WorldState.soil`，`SoilSystem`（id 56）每个世界日
// 写一条 `SetLastRun`；1,000 tick 只有 41 个世界日，没有跨过世界年边界，所以
// 没有 `SetSoilDepth`、没有表土损失、没有折产、没有粮食与运输变化。
//
// 结果是：六臂的 alive/births/deaths、逐地点死亡、GRAIN 与 transport 与 R77 逐位相同，
// 只有 `state_hash` 因 schema 39 与每日 `SetLastRun` 全换。band 一个字都不动。
//
// 读数来自 `jobs/r78-topsoil/measured-arms.json`（`Baseline::measure` 的完整报告）。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const measured = JSON.parse(
  readFileSync("jobs/r78-topsoil/measured-arms.json", "utf8"),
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

baseline.job = "r78-topsoil";

const reasonMarker = "\n\nR78（2026-12-01，表土存量与 schema 39 重钉）";
const reasonSuffix =
  reasonMarker +
  "：`WorldState` 末尾追加 `soil`（schema 38→39），`SoilSystem`（id 56）每个世界日写一条 " +
  "`SetLastRun`；六臂是 1,000 beings / 1,000 ticks（41 个世界日），没有跨过世界年边界，" +
  "因此没有 `SetSoilDepth`、没有表土损失、没有折产。`trade_off` 仍 752/0/248，其余五臂 " +
  "1,000/0/0；逐地点死亡、`grain_by_location` 与 transport 四项与 R77 逐位相同，六条 " +
  "`state_hash` 全换。没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR78 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `Baseline::measure` 在 schema 39 的同一 build 上重测（完整读数在 " +
  "`jobs/r78-topsoil/measured-arms.json`，`just test-population` 的改前原始输出在 " +
  "`jobs/r78-topsoil/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r78-topsoil/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync(
  "jobs/r78-topsoil/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log(`repinned ${Object.keys(report).length} arms`);
