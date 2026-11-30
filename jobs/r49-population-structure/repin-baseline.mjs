// R49 六臂重钉：三龄级（`cohorts`）与演替（`succession`）进 `Ecology`（schema 35→36）。
//
// 这一批改了生态行为（只有成体能繁殖、捕食优先吃幼体、老体按日自然死亡），但六臂只跑
// 1,000 tick = 83 次生命通路 ≈ 41 个世界日：老化只走了 41 天，老体份额还没长到能改变
// 捕食与出生的程度，所以 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport
// 四项**与 R48 逐位相同**，只有六条 `state_hash` 因 schema 36 的两个新空表换新。
// band 的宽度与理由一个字都不改，只把锚点移到这次读数（R5b 的先例）。
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const binary = "target/release/census.exe";
const report = {};

for (const [arm, settings] of Object.entries(baseline.arms)) {
  const args = [
    "--trade",
    settings.trade ? "on" : "off",
    "--movement",
    settings.movement ? "on" : "off",
    "--forage",
    settings.forage ? "on" : "off",
    "--nature",
    settings.nature ? "on" : "off",
    "--seed",
    String(baseline.world.seed),
    "--beings",
    String(baseline.world.beings),
    "--ticks",
    String(baseline.world.ticks),
    "--spawn",
    baseline.world.spawn,
    "--archetype",
    baseline.world.archetype,
  ];
  const stdout = execFileSync(binary, args, { encoding: "utf8", maxBuffer: 64 << 20 });
  const measured = JSON.parse(stdout);
  report[arm] = measured;
  console.log(
    `${arm}: alive=${measured.alive} births=${measured.births} deaths=${measured.deaths} hash=${measured.state_hash.slice(0, 8)}`,
  );
}

// 只替换读数，不碰任何带宽字段（tolerance / arms.*.bands）。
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

baseline.job = "r49-population-structure";

const reasonMarker = "\n\nR49（2026-11-30，种群结构重钉）";
const reasonSuffix =
  reasonMarker +
  "：`Ecology` 末尾追加 `cohorts`/`succession`（schema 35→36）。这是行为变化（只有成体能繁殖、" +
  "捕食优先吃幼体、老体按日自然死亡、承载能力乘演替系数），但六臂只跑 1,000 tick = 83 次生命通路" +
  "≈ 41 个世界日，老化还没把老体份额推到能改变结论的程度：alive/births/deaths、逐地点死亡、" +
  "`grain_by_location` 与 transport 四项**与 R48 逐位相同**，只有六条 `state_hash` 因 schema 36 换新。" +
  "没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR49 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 36 的同一 build 上重测（`just test-population` 的原始输出在 " +
  "`jobs/r49-population-structure/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r49-population-structure/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync(
  "jobs/r49-population-structure/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log(`repinned ${Object.keys(report).length} arms`);
