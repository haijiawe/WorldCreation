// R41：把 docs/15-144-grid-audit.csv 的 S6-E3 从 D2 升到 D3。
// 只改 project_level / gap / next_batch 三列；其余 12 列逐字保留。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const text = readFileSync(path, "utf8");
const lines = text.split(/\r?\n/);
const header = lines[0];
if (!header.startsWith("cell_id,scale_id,scale,system_id,system,design_status,project_level,")) {
  throw new Error("表头不是预期形状，拒绝改");
}

const newGap = [
  "R11b 对齐年均 2297.73 mm；R11c1 256 天分块二态 Markov；R11c2 逐月初始/转移 + Alptal 160 桶经验强度；R11c3 加 15–36 天连旱风险表。",
  "R39 补分布级回放：8 seed × 6 年 17520 天、湿日率 563.1‰ vs 564.9‰、湿日均 11.2 vs 11.1 mm、P99 59.0 vs 59.9 mm、干段均值 3.1 vs 3.0 天、干段最大 36 vs 36、年雨 2311.9 vs 2297.7 mm、12 个月湿日率全部在 ±40‰ 内。",
  "**D3 边界（R41 裁定）**：回放是分布级 + 机制级——单日不对照真实日期（引擎 day_index 按 365 天/年推进、与真实公历逐年偏移；模型是随机 Markov，不重演历史），任意 tick 的降雨可由 rain_on 纯函数重算并解释。",
  "剩余 gap：26–35 天 0‰ 的样本过拟合风险、真实 GIS 流域边界与子流域划分；口径见 docs/18-d3-feasibility.md §3.1。",
].join("");

let hit = 0;
const out = lines.map((line) => {
  if (!line.startsWith("S6-E3,")) return line;
  const f = line.split(",");
  if (f.length !== 15) throw new Error(`S6-E3 有 ${f.length} 列，不是 15`);
  if (f[6] !== "D2") throw new Error(`S6-E3 的 project_level 是 ${f[6]}，不是 D2`);
  f[6] = "D3";
  f[12] = newGap;
  f[13] = "后续";
  f[14] = "2026-11-30";
  hit += 1;
  return f.join(",");
});

if (hit !== 1) throw new Error(`S6-E3 命中 ${hit} 行，应为 1`);
writeFileSync(path, out.join("\n"));

// 自检：每行 15 列，等级统计
const rows = out.filter((l) => l.trim() && !l.startsWith("cell_id,"));
const counts = { D1: 0, D2: 0, D3: 0, "N/A": 0 };
for (const row of rows) {
  const f = row.split(",");
  if (f.length !== 15) throw new Error(`行 ${f[0]} 有 ${f.length} 列`);
  counts[f[6]] = (counts[f[6]] || 0) + 1;
}
console.log("rows", rows.length, JSON.stringify(counts));
