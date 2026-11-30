// R29 人口六臂重钉：schema 30→31、WorldState 末尾多空的 health 免疫表。
// census 排除了 SEIR(52)，所以计数、逐地点死亡、粮食与运输必须逐位不变；
// 六条 state_hash 只因 schema 31 与空的 health 表换新。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "77f326340323ee9e134050f866815d833ee29c69dea84ae407d1a8cd4644bea5",
  trade_on: "6a2a89f950de072eea73e1d87de2be6b6cf6bafdbc03b4aa6b421f379e71386c",
  movement_on: "7e54777168aafe067b89dcd86b33bfc51396824e617237daf2f84e8118f9b2fc",
  world_live: "9a969551e5ec40b66362a005e4cde1c163dffea01782f1c8d14a33aa6b11cf0e",
  forage_only: "5b4ad68d8abb42308919198abcabda360ae865b960b9b5b06bed376c4528e2ab",
  nature_live: "451df5d2564e9caf14ecebf9edf5cb67dc794ad8d03717580912f7d52aa9020f",
};

for (const [arm, hash] of Object.entries(measured)) {
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r29-disease-medical";
const reasonMarker = "\n\nR29（2026-11-29，疾病与医疗）";
const reasonSuffix =
  reasonMarker +
  "：`WorldState` 末尾追加 `health`（空的免疫到期表），`SchemaVersion` 30 → 31。" +
  "六臂仍是 1,000 beings / 1,000 ticks；census 的 `ABSENT_SYSTEM_IDS` 仍排除 `SeirSystem`（52），" +
  "所以疾病不会进入这一测量，alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项逐位未变" +
  "（746/0/254、988/0/12 等六组全部复现），六条 `state_hash` 仅因 schema 31 与空的 `health` 表换新。" +
  "没有一条 band 被放宽或收紧。真实世界的 SEIR 暴露/恢复/免疫/治疗位与 `worldctl info.health` " +
  "另由 1000 人 1,000 tick 快照（41 活跃病例、33 暴露、8 感染、98 免疫、1 在治）与 SEIR 单测守住。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR29 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在同一 build 上重测，原始输出在 " +
  "`jobs/r29-disease-medical/test-population.txt`，重钉脚本是 `jobs/r29-disease-medical/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
