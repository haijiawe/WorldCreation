// R50 收口：把 144 格里的 S6-E16 与 S7-E16 从 D1 升到 D2。
//
// 只改这两行，字段内不允许英文逗号（CSV 没有引号），写回后逐行校验列数。

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "15-144-grid-audit.csv");
const text = readFileSync(path, "utf8");
const lines = text.split("\n");
const header = lines[0].split(",");
if (header.length !== 15) throw new Error(`表头不是 15 列：${header.length}`);

/** 构造一行 15 列，字段内不许出现英文逗号。 */
function row(fields) {
  for (const [name, value] of Object.entries(fields)) {
    if (value.includes(",")) throw new Error(`${name} 里有英文逗号：${value}`);
  }
  const ordered = [
    fields.cell_id,
    fields.scale_id,
    fields.scale,
    "E16",
    "创作/模组/编辑器",
    "D",
    "D2",
    fields.code_evidence,
    fields.test_evidence,
    fields.data_evidence,
    "none",
    "jobs/r50-mod-sandbox/23-world-replay.json first_divergence=null",
    fields.gap,
    fields.next_batch,
    "2026-11-30",
  ];
  if (ordered.length !== 15) throw new Error(`行不是 15 列：${ordered.length}`);
  return ordered.join(",");
}

const code =
  "crates/app-api/src/content/rules.rs:30;crates/app-api/src/content/migrate.rs:36;" +
  "crates/app-api/src/content/store.rs:363;tools/dev/worldctl/src/commands.rs:1320";
const tests =
  "crates/app-api/src/content/rules.rs:370;crates/app-api/src/content/migrate.rs:492;" +
  "crates/app-api/src/content/store.rs:1634;jobs/r50-mod-sandbox/08-conflict-rules.json 严格编译 exit 1";
const data =
  "jobs/r50-mod-sandbox/01-builtin-inspect.json;03-v1-inspect.json;04-v1-migrate.json;" +
  "06-v1-migrate-again.json;07-manifest-equivalence.json";
const gap =
  "能力只是声明不授权代码执行；无热加载；无多包合并；迁移只有 1→2；manifest 字节因 key 排序重排";
const next = "后续（E16 只到格式版本与规则集编译 v1）";

const replacements = new Map([
  ["S6-E16", row({ cell_id: "S6-E16", scale_id: "S6", scale: "区域/局地", code_evidence: code, test_evidence: tests, data_evidence: data, gap, next_batch: next })],
  ["S7-E16", row({ cell_id: "S7-E16", scale_id: "S7", scale: "文明", code_evidence: code, test_evidence: tests, data_evidence: data, gap, next_batch: next })],
]);

let replaced = 0;
const output = lines.map((line) => {
  const cell = line.split(",")[0];
  const replacement = replacements.get(cell);
  if (replacement === undefined) return line;
  if (line.split(",").length !== 15) throw new Error(`${cell} 原来是 ${line.split(",").length} 列`);
  replaced += 1;
  return replacement;
});
if (replaced !== 2) throw new Error(`只该替换 2 行，实际 ${replaced}`);
writeFileSync(path, output.join("\n"), "utf8");

// 写回后重新读一遍，逐行校验列数并统计 D 级。
const check = readFileSync(path, "utf8").split("\n").filter((line) => line.length > 0);
const counts = new Map();
for (const [index, line] of check.entries()) {
  const columns = line.split(",");
  if (columns.length !== 15) throw new Error(`第 ${index + 1} 行是 ${columns.length} 列`);
  if (index === 0) continue;
  counts.set(columns[6], (counts.get(columns[6]) ?? 0) + 1);
}
const total = [...counts.values()].reduce((sum, value) => sum + value, 0);
console.log(`rows=${check.length - 1} total=${total}`);
console.log([...counts.entries()].sort().map(([level, count]) => `${level} ${count}`).join(" / "));
