// R27 人口六臂重钉：schema 28→29、Society 多两张空家庭表、注册表多第 50 个 FamilySystem。
// 计数、逐地点死亡、粮食与运输必须逐位不变；六条 state_hash 必须全部换新。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "f5bf3b13acfd0d9aec361343e6ee0f191bc7d3594fd5752916c6ee27225fe10f",
  trade_on: "f31a4a38ea2a5da864f8287c1a208486f89ca6259a99a0ae047e6ff2fcc5f819",
  movement_on: "29c29195bf6738cd1dc4055fef0c975123efc3f04cfee921904b565fc457b5fa",
  world_live: "b00ca839147c19bc391472bef0004d7ad3766fe568ea76d10e12417054ec8e08",
  forage_only: "b559492126e9eae1b81885cc3636f35d2fb256745f31d631a8c94de2c2b0ed89",
  nature_live: "d2661a03f11dc4a15908bbee62656bb645daf1e628e43648ae426ed1e234bdd3",
};

for (const [arm, hash] of Object.entries(measured)) {
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r27-family-v1";
const reasonMarker = "\n\nR27（2026-11-29，婚姻/监护/继承）";
const reasonSuffix =
  reasonMarker +
  "：`Society` 末尾追加 `marriages` 与 `guardians`，" +
  "`SchemaVersion` 28 → 29，注册表多第 50 个系统 `FamilySystem`（id 53，日频）。六臂仍是 " +
  "1,000 beings / 1,000 ticks；census 夹具不经过 `materialise`，`Society.births` 为空，" +
  "婚姻的出生台账前置校验使 `marriages` 也为空，所以 alive/births/deaths、逐地点死亡、" +
  "逐市场 GRAIN 与运输四项逐位未变，六条 `state_hash` 仅因 schema 29、两张空家庭表与 " +
  "`FamilySystem` 的 `SetLastRun` 换新。没有一条 band 被放宽或收紧。" +
  "真实世界的婚姻、监护与遗产另由 `world-sim` 的 `family`/`aging` 单测与 28 人、1000 人真实快照审计守住。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR27 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在同一 build 上重测，原始输出在 " +
  "`jobs/r27-family-v1/test-population.txt`，重钉脚本是 `jobs/r27-family-v1/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
