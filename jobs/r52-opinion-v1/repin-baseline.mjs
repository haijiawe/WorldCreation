// R52 六臂重钉：`WorldState` 末尾追加 `public_opinion`（schema 37→38），注册表多第 52 个系统
// `OpinionSystem`（id 55，日频）。
//
// 六臂只跑 1,000 tick（约 41 个世界日），六个臂里没有任何一个区域被登记过审查、也没有人挤到
// 饥饿压力足以把传言推过 7,000，而舆论段开局是全中性（5,000/0/0），所以 alive/births/deaths、
// 逐地点死亡、`grain_by_location` 与 transport 四项与 R51 逐位相同，只有六条 `state_hash`
// 因 schema 38、空的 `public_opinion` 段与第 52 个系统的 `SetLastRun` 换新。
//
// 读数来自 `jobs/r52-opinion-v1/census-six-arms.json`（同一个 `census` 在 schema 38 的
// release build 上跑出来的），本脚本只把它们写回基线，band 一个字都不动。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const report = JSON.parse(
  readFileSync("jobs/r52-opinion-v1/census-six-arms.json", "utf8"),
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

baseline.job = "r52-opinion-v1";

const reasonMarker = "\n\nR52（2026-11-30，舆论与信息失真重钉）";
const reasonSuffix =
  reasonMarker +
  "：`WorldState` 末尾追加 `public_opinion`（审查等级与逐区域信任/传言/失真，schema 37→38），" +
  "注册表多第 52 个系统 `OpinionSystem`（id 55，日频）。六臂仍是 1,000 beings / 1,000 ticks" +
  "（约 41 个世界日）：六个臂都没有登记审查、也没有把任何区域推到饥饿压力足以触发传言高峰，" +
  "舆论段开局即全中性，所以 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport" +
  " 四项**与 R51 逐位相同**（746/0/254、988/0/12 六组复现），只有六条 `state_hash` 因 schema 38、" +
  "空的 `public_opinion` 段与第 52 个系统的 `SetLastRun` 换新。没有一条 band 被放宽或收紧" +
  "——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR52 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 38 的 release build 上重测（原始读数在 " +
  "`jobs/r52-opinion-v1/census-six-arms.json`），重钉脚本是 " +
  "`jobs/r52-opinion-v1/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(report).length} arms`);
