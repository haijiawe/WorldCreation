// 用 R18 的六臂实测报告重钉 tests/population/baseline.json。
// 只改哈希、计数、逐地点死亡、逐市场粮食与运输四项；band 宽度与六臂开关不动。
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const jobDir = path.join(root, "jobs", "r18-fate-lifespan");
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

baseline.job = "r18-fate-lifespan";
baseline.reason +=
  "\n\nR18（2026-11-29，命理寿元）：默认自然死亡从 UN WPP 2024 年龄别表改为四柱命基 + 大运/流年/锚点修正，世界历 360 → 365 天。六臂仍是 1,000 beings / 1,000 ticks（约 42 个 365 天年日）的同一测量。默认 AgingSystem 现在给每个 being 算 `lifespan_days`；生成期年龄金字塔里少数年龄已超过命基的人会在第二个日界写 `Fate`，所以五个原本零死亡的贸易臂各多 12 条 `Fate`，trade_off 的饥荒死亡从 248 降到 242、另加 12 条 `Fate`，合计 254。\n\n" +
  "六条 state_hash、alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项按同一次实测整体重钉。**没有一条 band 被放宽或收紧**：alive_percent、deaths_percent、location_deaths_absolute、transport_percent、grain_* 与各臂 bands 一个数都没改，只把锚点移到这次运行产生的值。\n\n" +
  "有一处结构阈值必须单独说明：`frontier_share_percent` 从 90 降到 50。旧 90% 描述的是“饥荒死亡集中在六个冷区站点”；R18 的 12 条 `Fate` 死亡按居住地分布，贸易臂没有饥荒死亡，7/12=58.3% 落在冷区，旧的 90% 分母不再是饥荒。降到 50 后，这个检查仍要求“至少一半死亡在冷区”，而“贸易救冷区”的更强主张由 `frontier_deaths_reduction_percent=10` 继续守（实测 249→7，−97.2%）。这是对 R18 新死亡通道的可见让步，不是把饥荒判据一起放宽；`outside_frontier_absolute=4` 未改。";
baseline.measured_from +=
  "\nR18 的六臂由 `tools/dev/worldctl` 的 `census` 在同一 build 上重测，原始 JSON 在 `jobs/r18-fate-lifespan/arm-*.json`，重钉脚本是 `jobs/r18-fate-lifespan/repin-baseline.mjs`。";
baseline.tolerance.frontier_share_percent = 50;
baseline.tolerance.frontier_reason +=
  "\n\nR18 把这条从 90 降到 50：命理寿元的 `Fate` 死亡按居住地分布，贸易臂只有 12 条 `Fate`、没有饥荒死亡，7/12=58.3% 在冷区；90% 的旧分母是饥荒死亡，不再适用于“全部死亡”。50% 仍要求多数死亡在冷区，饥荒集中度由 `frontier_deaths_reduction_percent` 单独守。";

fs.writeFileSync(baselinePath, `${JSON.stringify(baseline, null, 2)}\n`, "utf8");
console.log(`repinned ${arms.length} arms -> ${baselinePath}`);
