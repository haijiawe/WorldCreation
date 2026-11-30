// R47 六臂重钉：`WorldRules` 末尾追加 `civil`（文明法七字段，schema 34→35），
// 默认值逐位等于 R27 的常量，所以婚姻、继承、监护的实际行为不变，六臂只换六条
// `state_hash`。alive/births/deaths、逐地点死亡、transport 四项与 R46 逐位相同，
// 见 `jobs/r47-civil-law/test-population-before-repin.txt`。
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const jobDir = "jobs/r47-civil-law";
mkdirSync(jobDir, { recursive: true });
copyFileSync(".tmp/r47-test-population.txt", `${jobDir}/test-population-before-repin.txt`);

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "3daa10046afc930f20630c41bc9b0ee0bf1cc3f66fc7cfbc1659cf02281f0e5f",
  trade_on: "5910a8d79bdfbfeb0d23d9150b8c34e71b17211917f69653a5f3a05f033b1575",
  movement_on: "5f8affc9e00c5fe2464155092b9b2576b9fb7f1a3fbd0d2ba020fc4fe142aed4",
  world_live: "a59c86595b8b0e08f800bbe4b83f89deea1750edfe6140dbf8399060c866192b",
  forage_only: "9f3643c2905bfaeadd06f92cde399f7c90be3c18b7a741ecc17d7c808566cece",
  nature_live: "2207c03e3505f979a0d32c814fc75542979f9e835cb05c470696dc2fd92ac44b",
};

for (const [arm, hash] of Object.entries(measured)) {
  if (!baseline.arms[arm]) throw new Error(`baseline 没有 arm ${arm}`);
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r47-civil-law";
const reasonMarker = "\n\nR47（2026-11-30，文明法重钉）";
const reasonSuffix =
  reasonMarker +
  "：`WorldRules` 末尾追加 `civil`（成年年龄、婚配年龄差、每日婚配上上限、男女可婚上限、" +
  "遗产税率、继承顺序第一层，schema 34→35）。默认值逐位等于 R27 的常量，六臂的 " +
  "alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 四项全部与 R46 逐位相同，" +
  "只有六条 `state_hash` 因 schema 35 换新。没有一条 band 被放宽或收紧。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR47 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `worldctl::census::run` 在 schema 35 的同一 build 上重测，原始输出在 " +
  "`jobs/r47-civil-law/test-population-before-repin.txt`，重钉脚本是 " +
  "`jobs/r47-civil-law/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
