// R28 人口六臂重钉：schema 29→30、Physical 末尾多空的 cities 表。
// 计数、逐地点死亡、粮食与运输必须逐位不变；六条 state_hash 必须全部换新。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "13a66168f136d751e1f93c664e373353682f5d13780ef3c4ac2749383b5e42dd",
  trade_on: "615251feeb4cb626cc5aecbdd9df0c17f7145d4c78803f0366b5e6dc408097bf",
  movement_on: "696f52a08c503596e295771a6278e7250e654c4acd1b1d0918e8c220ff1fa7de",
  world_live: "e56358313a2286cfe5a8667e119fb42fadd7fb37118bce23f69c3bec25f3d5a9",
  forage_only: "fc488909daf8118cc28ee277bef8dfd600124434eb49c93e02a6df35f7686c67",
  nature_live: "a7eb1009a94417662370e49815e066f64176e403b4cd4922904de1dfb179d985",
};

for (const [arm, hash] of Object.entries(measured)) {
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r28-city-hierarchy";
const reasonMarker = "\n\nR28（2026-11-29，城市层级）";
const reasonSuffix =
  reasonMarker +
  "：`Physical` 末尾追加 `cities`，`SchemaVersion` 29 → 30。六臂仍是 1,000 beings / " +
  "1,000 ticks；census 路径不经过 `materialise`，`cities` 为空，所以 alive/births/deaths、" +
  "逐地点死亡、逐市场 GRAIN 与运输四项逐位未变（746/0/254、988/0/12 等六组全部复现），" +
  "六条 `state_hash` 仅因 schema 30 与空的 `cities` 表换新。没有一条 band 被放宽或收紧。" +
  "真实世界的 7 城 / 14 地点、城市投影与 UI 另由 `app-api` 物化测试、" +
  "`state_view` 城市测试、Studio 城市表用例与 28 人、1000 人真实 `worldctl` 快照审计守住。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR28 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在同一 build 上重测，原始输出在 " +
  "`jobs/r28-city-hierarchy/test-population.txt`，重钉脚本是 `jobs/r28-city-hierarchy/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
