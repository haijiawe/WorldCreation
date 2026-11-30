// R26 人口六臂重钉：schema 27→28 只改快照字节，alive/births/deaths、逐地点死亡、粮食与运输必须逐位不变。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));

const measured = {
  trade_off: "1193e4f1b0964483cb65baac39dd5884a553ebdd95991c39d0a094559c6ac599",
  trade_on: "962dfc4c924c90d7765a8b236e0d64334e385d9c12cc027bdec40b3573f1c4ea",
  movement_on: "791d0af5dfa3ac2fc2feb32955d10c8a459716769e308bc020c8ff3f0602028f",
  world_live: "42d4807ca94f041419e34a97dfccee2ea995ad67760627beb952d7824a155c4d",
  forage_only: "ea2a9a3f894d4492a26da176ac503bf1702d914d6dcf7eb000dab57c7fe47cc9",
  nature_live: "d000c8ceccb277234319ef0351eb7e5db70b17ffcefe0b9e811602b2a3658eda",
};

for (const [arm, hash] of Object.entries(measured)) {
  baseline.arms[arm].state_hash = hash;
}

baseline.job = "r26-household-entity";
baseline.reason +=
  "\n\nR26（2026-11-29，户实体）：`Society` 末尾追加 `households`（户号、成立 tick、成员表），" +
  "`SchemaVersion` 27 → 28。六臂仍是 1,000 beings / 1,000 ticks；census 夹具不经过 `materialise`，" +
  "`Society.households` 为空，所以 alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项逐位未变，" +
  "六条 `state_hash` 仅因 schema 28 与空 `households` 表换新。没有一条 band 被放宽或收紧。" +
  "默认年的开局 14 户与新生儿入籍另由 `app-api` 物化测试、`birth`/`applier` 单测与真实 `worldctl` 快照审计守住。";
baseline.measured_from +=
  "\nR26 的六臂由同一个 `worldctl::census::run` 在同一 build 上重测，原始输出在 " +
  "`jobs/r26-household-entity/test-population.txt`，重钉脚本是 `jobs/r26-household-entity/repin-baseline.mjs`。";

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(measured).length} arms`);
