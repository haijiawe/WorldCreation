// R81 六臂重钉：schema 40 追加 `WorldState.parcel_practices`（空的地块措施簿）。
// 六臂全部是 `generic`，`P` 与 R79 逐位相同；1,000 tick 内也没有人发
// `set_parcel_practice`，所以措施表始终为空，`SoilSystem` 的聚合仍走旧路径。
//
// 结果是：六臂的 alive/births/deaths、逐地点死亡、GRAIN 与 transport 与 R79 逐位相同，
// 只有 `state_hash` 因 schema 40 与空表的长度前缀全换。band 一个字都不动。
//
// 读数来自 `jobs/r81-contour/measured-arms.json`（`Baseline::measure` 的完整报告）。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const measured = JSON.parse(
  readFileSync("jobs/r81-contour/measured-arms.json", "utf8"),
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

baseline.job = "r81-contour";

const reasonMarker = "\n\nR81（2026-12-02，等高耕作与 schema 40 重钉）";
const reasonSuffix =
  reasonMarker +
  "：`WorldState` 末尾追加 `parcel_practices`（schema 39→40，空的 `PracticeBook`）。" +
  "六臂是 1,000 beings / 1,000 ticks，所有地块都是缺省的 `generic`，也没有人发 " +
  "`set_parcel_practice`，所以 `P` 与 R79 逐位相同；`trade_off` 仍 752/0/248，其余五臂 " +
  "1,000/0/0。逐地点死亡、`grain_by_location` 与 transport 四项与 R79 逐位相同，六条 " +
  "`state_hash` 全换。没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR81 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `Baseline::measure` 在 schema 40 的同一 build 上重测（完整读数在 " +
  "`jobs/r81-contour/measured-arms.json`，`just test-population` 的改前原始输出在 " +
  "`jobs/r81-contour/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r81-contour/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync(
  "jobs/r81-contour/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log(`repinned ${Object.keys(report).length} arms`);
