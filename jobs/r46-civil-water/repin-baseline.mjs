// R46 六臂重钉：`WaterNet` 末尾追加六个调水数组（schema 33→34），且文明层调水开始生效。
// 只换六条 state_hash：`every_arm_stays_inside_the_committed_baseline_bands` 仍通过，
// 说明 alive/births/deaths、逐地点死亡、粮食与运输四项都没被调水改动——因为调水只补
// **生活用水**缺口，不补贴农业灌溉（见 `jobs/r46-civil-water/contract.md` §3.2）。
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const jobDir = "jobs/r46-civil-water";
mkdirSync(jobDir, { recursive: true });
copyFileSync(".tmp/r46-test-population-2.txt", `${jobDir}/test-population-before-repin.txt`);

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "6fcf90d478cc95f5d905fe560b1960512f5e9071f7dda34965476c965392cce7",
  trade_on: "939786793cf74ff33f7b852039e8bab375e45531b330ecd3b7dafeb6fd72a056",
  movement_on: "78aa940a47d0a95bc37fb83c7dd55ccf4bc75d0cd07c830c183d7477a27feec8",
  world_live: "c8f9509229189dc18039cbd70715aa0def8f86e71a8ddcee057d033959c6e8e6",
  forage_only: "0897c90a0080b078282f4ebe8c6884968cd6d23841f866baf9e3617f2caa2db5",
  nature_live: "46cf5632ea03643d7f6687b973add67c2ceb2610e65d77a5b0b15f3d7c2eb8a7",
};

for (const [arm, hash] of Object.entries(measured)) {
  if (!baseline.arms[arm]) throw new Error(`baseline 没有 arm ${arm}`);
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r46-civil-water";
const reasonMarker = "\n\nR46（2026-11-30，文明层调水重钉）";
const reasonSuffix =
  reasonMarker +
  "：`WaterNet` 末尾追加 `transferred_in/out_ml_day`、`transfer_lost_ml_day` 与三者的累计" +
  "（schema 33→34），`hydrology_system` 在单块水账之后接文明层跨块调水。调水的上限只认" +
  "**生活用水缺口**（`domestic_demand − supplied`），不补贴农业灌溉，所以六臂的 alive/births/deaths、" +
  "逐地点死亡、`grain_by_location` 与 transport 四项全部落在既有 band 内，只有六条 `state_hash` " +
  "因 schema 34 与调水的日账数组换新。没有一条 band 被放宽或收紧。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR46 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在 schema 34 的同一 build 上重测，原始输出在 " +
  "`jobs/r46-civil-water/test-population-before-repin.txt`，重钉脚本是 " +
  "`jobs/r46-civil-water/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
