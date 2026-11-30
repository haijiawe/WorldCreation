// R40 人口六臂重钉：R35（CityReference.utc_offset_minutes，schema 31→32）与
// R38（Physical.celestial，schema 32→33）都只改快照字节，且两批都没复跑六臂。
// 本批在 schema 33 同一 build 上重测：计数、逐地点死亡、粮食与运输逐位不变，
// 六条 state_hash 只因此换新。
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const jobDir = "jobs/r40-ledger-cleanup";
mkdirSync(jobDir, { recursive: true });
copyFileSync(".tmp/r40-test-population-1.txt", `${jobDir}/test-population-before-repin.txt`);

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "94cc8440f7ace26a0a4f62c8cb4176bfdf0ab8eac8194afb1a358b6f8fd229b4",
  trade_on: "fa2c9fff3abff50bd34637490890fb40c503084f3bb7c104bacaeb0ababe9a90",
  movement_on: "2805b8ccf3ed89a5c903519bf7f7aadfbce73309611cac5068e380ab5520bc1f",
  world_live: "24b79453298c619fdfb856efda967fb7c23e18878f72e0daa3bbd8b01d683c66",
  forage_only: "40095935fd06abff018897dff8240a6427352b972151f04355dab4e3bc55d19d",
  nature_live: "f65b7fd8102b6ba1e6e5eb71369b3d575febe2fbfcb85d0ba6590b170148edf0",
};

for (const [arm, hash] of Object.entries(measured)) {
  if (!baseline.arms[arm]) throw new Error(`baseline 没有 arm ${arm}`);
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r40-ledger-cleanup";
const reasonMarker = "\n\nR40（2026-11-30，清账重钉）";
const reasonSuffix =
  reasonMarker +
  "：R35 给 `CityReference` 末尾追加 `utc_offset_minutes`（schema 31→32）、R38 给 `Physical` 末尾追加 " +
  "`celestial`（schema 32→33），两次都只改快照字节，且 R35/R38 都没复跑六臂。本批用同一个 " +
  "`worldctl::census::run` 在 schema 33 的同一 build 上重测：六臂 alive/births/deaths、逐地点死亡、" +
  "逐市场 GRAIN 与运输四项全部落在既有 band 内（`746/0/254`、`988/0/12` 六组逐位复现），" +
  "`every_arm_stays_inside_the_committed_baseline_bands` 通过；六条 `state_hash` 仅因 schema 32/33 与 " +
  "`celestial`/`utc_offset_minutes` 字段换新。没有一条 band 被放宽或收紧，也没有改 transport/grain 的锚点值。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR40 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在 schema 33 的同一 build 上重测，原始输出在 " +
  "`jobs/r40-ledger-cleanup/test-population-before-repin.txt`，重钉脚本是 `jobs/r40-ledger-cleanup/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
