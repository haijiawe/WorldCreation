// R76 六臂重钉：气候码派生地形，跨区路程按高程差加跳。
//
// 这不是只换字节：`logistics_system::route_hops` 与 `trade_system::hops_between` 都读了
// `terrain::extra_hops`，所以市场粮仓在雨林与草原之间重分配，运输的 burned 也因路程变长而上升。
// `trade_off` 没有贸易，alive/births/deaths 与 hash 逐位未动；其余五臂 hash 全换，人口计数仍
// 是 1,000 存活 / 0 死（trade_off 的 248 条饥饿死亡不变）。
//
// 读数来自 `jobs/r76-terrain/measured-arms.json`（`tests/population/examples/dump.rs` 临时诊断，
// 同一个 `Baseline::measure` 跑出来的完整报告）。本脚本只把读数写回基线，band 一个字都不动。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const measured = JSON.parse(
  readFileSync("jobs/r76-terrain/measured-arms.json", "utf8"),
);

const report = {};
for (const entry of measured) {
  report[entry.arm] = entry.report;
}

// 只替换读数，不碰任何带宽字段（tolerance / arms.*.bands）。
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

baseline.job = "r76-terrain";

const reasonMarker = "\n\nR76（2026-12-01，地形派生与运输阻力重钉）";
const reasonSuffix =
  reasonMarker +
  "：每个气候码有一套现实参照城市中心 ±0.25° 的局部地形剖面（15 城 × 25 点，SRTM90m / 高纬 ASTER30m），" +
  "区域 `y`（0 海岸 / 1 内陆 / 2 高地）映射成低地/内陆/高地三档高程与坡度；" +
  "跨区路程按 `extra_hops = min(2, |Δelevation| / 250 m)` 加跳，`logistics_system::route_hops` 与 " +
  "`trade_system::hops_between` 都读它。世界状态没有新增字段，`SchemaVersion` 仍是 38；" +
  "这不是真实 DEM 栅格或世界坐标，`S6-E1`/`S7-E1` 仍是 D2。六臂仍是 1,000 beings / 1,000 ticks：" +
  "`trade_off` 没有贸易，alive/births/deaths、逐地点死亡、粮食、运输与 `state_hash` 逐位未动；" +
  "其余五臂人口计数不变（1,000 存活 / 0 死），但跨区运价上升使雨林市场库存回摆到草原" +
  "（`trade_on` 雨林 site 1 19,132 → 13,130 g、草原 site 1 817 → 3,194 g；`world_live` 雨林 site 1 " +
  "23,892 → 17,532 g、草原 site 1 848 → 3,230 g），`trade_on` 的 burned 3,875 → 4,458（路程变长），" +
  "六条 `state_hash` 中五条换新。没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR76 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `Baseline::measure` 在 schema 38 的同一 build 上重测（完整读数在 " +
  "`jobs/r76-terrain/measured-arms.json`，`just test-population` 的原始输出在 " +
  "`jobs/r76-terrain/test-population-before-repin.txt`），重钉脚本是 " +
  "`jobs/r76-terrain/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
writeFileSync(
  "jobs/r76-terrain/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
console.log(`repinned ${Object.keys(report).length} arms`);
