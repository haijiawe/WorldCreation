// R51 六臂重钉：`Polity` 末尾追加合法性、税收遵从、动荡度与上一世界日税入（schema 36→37）。
//
// 这一批是行为变化（抽税乘 `tax_compliance_bp`，初始 7,500；`PolitySystem` 每日重算合法性），
// 但六臂只跑 1,000 tick ≈ 41 个世界日，且六臂世界里没有人靠工钱活命（野食与耕地兜底），
// 所以 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项与 R49 逐位相同，
// 只有六条 `state_hash` 因 schema 37 与 `Polity` 的四个新标量换新。
//
// 读数来自 `jobs/r51-polity-v1/census-six-arms.json`（同一个 `census` 在 schema 37 的
// release build 上跑出来的），本脚本只把它们写回基线，band 一个字都不动。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const report = JSON.parse(
  readFileSync("jobs/r51-polity-v1/census-six-arms.json", "utf8"),
);

for (const [arm, measured] of Object.entries(report)) {
  const target = baseline.arms[arm];
  target.alive = measured.alive;
  target.births = measured.births;
  target.deaths = measured.deaths;
  target.deaths_by_location = measured.deaths_by_location;
  target.grain_by_location = measured.grain_by_location;
  target.transport = measured.transport;
  target.state_hash = measured.state_hash;
}

baseline.job = "r51-polity-v1";

const reasonMarker = "\n\nR51（2026-11-30，政治 v1 重钉）";
const reasonSuffix =
  reasonMarker +
  "：`Polity` 末尾追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day`" +
  "（schema 36→37），注册表多第 51 个系统 `PolitySystem`（id 54，日频），抽税乘" +
  " `tax_compliance_bp`（合法性 5,000 时派生 7,500，即 75%）。六臂仍是 1,000 beings /" +
  " 1,000 ticks（约 41 个世界日）：alive/births/deaths、逐地点死亡、`grain_by_location` 与" +
  " transport 四项**与 R49 逐位相同**（746/0/254、988/0/12 六组复现），只有六条 `state_hash`" +
  " 因 schema 37 与四个新标量换新。没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR51 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 37 的 release build 上重测（原始读数在 " +
  "`jobs/r51-polity-v1/census-six-arms.json`），重钉脚本是 " +
  "`jobs/r51-polity-v1/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(report).length} arms`);
