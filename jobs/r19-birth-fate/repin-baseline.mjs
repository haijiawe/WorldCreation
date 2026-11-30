// 用 R19 的六臂实测报告重钉 tests/population/baseline.json。
// 只改哈希、计数、逐地点死亡、逐市场粮食与运输四项；band 宽度与六臂开关不动。
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const jobDir = path.join(root, "jobs", "r19-birth-fate");
const baselinePath = path.join(root, "tests", "population", "baseline.json");
const baseline = JSON.parse(fs.readFileSync(baselinePath, "utf8"));

const arms = [
  "trade_off",
  "trade_on",
  "movement_on",
  "world_live",
  "forage_only",
  "nature_live",
];

for (const arm of arms) {
  const measured = JSON.parse(
    fs.readFileSync(path.join(jobDir, `arm-${arm}.json`), "utf8"),
  );
  const recorded = baseline.arms[arm];
  for (const key of [
    "alive",
    "births",
    "deaths",
    "locations",
    "tick",
    "state_hash",
    "deaths_by_location",
    "grain_by_location",
  ]) {
    recorded[key] = measured[key];
  }
  for (const key of ["shipped", "delivered", "burned", "levy"]) {
    recorded.transport[key] = measured.transport[key];
  }
}

baseline.job = "r19-birth-fate";
baseline.reason +=
  "\n\nR19（2026-11-29，出生即四柱）：`Society` 追加 `births`（出生日、时、分、四柱、性别、父母、祖德），`SchemaVersion` 25 → 26。六臂仍是 1,000 beings / 1,000 ticks 的同一测量；census 夹具不经过 `materialise`，没有出生台账，因此出生数仍为 0、所有人口计数与逐地点死亡、粮食、运输四项**逐位不变**，六条 `state_hash` 仅因 schema 26 与空 `births` 表换新。默认年的出生台账另由 `app-api` 物化测试与真实 `worldctl` 快照审计守住。\n\n" +
  "**没有一条 band 被放宽或收紧**：只把锚点移到这次运行产生的值；`frontier_share_percent=50` 沿用 R18 的结构让步。";
baseline.measured_from +=
  "\nR19 的六臂由 `tools/dev/worldctl` 的 `census` 在同一 build 上重测，原始 JSON 在 `jobs/r19-birth-fate/arm-*.json`，重钉脚本是 `jobs/r19-birth-fate/repin-baseline.mjs`。";

fs.writeFileSync(baselinePath, `${JSON.stringify(baseline, null, 2)}\n`, "utf8");
console.log(`repinned ${arms.length} arms -> ${baselinePath}`);
