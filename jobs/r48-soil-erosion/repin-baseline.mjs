// R48 六臂重钉：土壤质地与侵蚀进 `farming` 的单产（`harvest_grams` 第 6 个参数）。
//
// 与 R47 的「只换 hash」不同，这一批**真的改行为**：每块田的收成乘上它所在气候的耕地地力
// （3,000–8,500 bp），所以 `grain_by_location` 与六条 `state_hash` 一起动。
// alive/births/deaths 与逐地点死亡按实测如实写回；band 的**宽度与理由一个字都没改**，
// 只把锚点移到这次运行产生的值（R5b 的先例）。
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

baseline.job = "r48-soil-erosion";

const reasonMarker = "\n\nR48（2026-11-30，土壤与侵蚀重钉）";
const reasonSuffix =
  reasonMarker +
  "：`harvest_grams` 多乘一个地力系数（`world_hydro::soil::farming_soil_bp`，3,000–8,500 bp，" +
  "由区域气候码的纯函数给出；`SchemaVersion` 仍是 35，没有新增状态）。这是 R5b 以来第一次" +
  "**单产本身**被改：`grain_by_location` 全线下移（savanna 两站点 −600 到 −1,600 g 最明显，" +
  "因为它是 1,000 mm 的壤质砂土、地力只有 5,714 bp），六条 `state_hash` 全换；" +
  "`alive`/`births`/`deaths` 与逐地点死亡、`transport` 四项按实测如实重钉。" +
  "没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR48 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 35 的同一 build 上重测（`just test-population` 的原始输出在 " +
  "`jobs/r48-soil-erosion/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r48-soil-erosion/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync("jobs/r48-soil-erosion/census-six-arms.json", JSON.stringify(report, null, 2) + "\n");
console.log(`repinned ${Object.keys(report).length} arms`);
