// 文档同步一致性检查（只读）。从仓库根运行：node jobs/docs-r8-r10-sync/check-docs-sync.mjs
import { readFileSync } from "node:fs";

const read = (p) => readFileSync(p, "utf8");
const c13 = read("docs/13-world-engine-core-rewrite.md");
const c14 = read("docs/14-execution-spec-v2.md");
const csv = read("docs/15-144-grid-audit.csv");
const agents = read("AGENTS.md");

const checks = [];
checks.push(["docs/13 状态行 R0–R10", c13.includes("R0–R10 批次链已收口")]);
checks.push([
  "docs/13 含 R8/R9/R10 小节",
  ["### R8 水账跨日蓄水", "### R9 食物与水经济", "### R10 `food_capacity` 语义统一"].every((s) => c13.includes(s)),
]);
checks.push(["docs/13 无「下一步 R2」", !c13.includes("下一步 R2")]);
checks.push([
  "docs/14 含 R8/R9/R10 行",
  ["| R8 水账跨日蓄水", "| R9 食物与水 1:1 重标", "| R10 `food_capacity` 语义统一"].every((s) => c14.includes(s)),
]);
checks.push(["docs/14 14 字段 / 49 系统", c14.includes("14 字段") && c14.includes("49 个系统")]);
checks.push(["AGENTS 不再单开英文注释批次", agents.includes("不再单开「英文注释中文化」批次")]);
checks.push(["AGENTS 终端脚本优先 Node", agents.includes("终端脚本优先用 Node")]);

const rows = csv.trim().split("\n").slice(1).map((line) => line.split(","));
const byId = new Map(rows.map((f) => [f[0], f]));
checks.push(["CSV 仍是 144 行", rows.length === 144]);
checks.push(["S1-E1 证据回填", (byId.get("S1-E1")?.[8] ?? "").includes("catalog.rs:312")]);
checks.push(["S1-E2 证据回填", (byId.get("S1-E2")?.[8] ?? "").includes("catalog.rs:332")]);
checks.push(["S5-E7 日期已改", byId.get("S5-E7")?.[14] === "2026-11-27"]);

const dist = rows.reduce((acc, f) => {
  acc[f[6]] = (acc[f[6]] ?? 0) + 1;
  return acc;
}, {});
checks.push([
  "D 分布 80/20/0/44",
  dist.D1 === 80 && dist.D2 === 20 && (dist["N/A"] ?? 0) === 44 && (dist.D3 ?? 0) === 0,
]);

let fail = 0;
for (const [name, ok] of checks) {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}`);
  if (!ok) fail++;
}
console.log(`合计：PASS ${checks.length - fail} / FAIL ${fail}`);
process.exit(fail ? 1 : 0);
