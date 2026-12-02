// R72：只改 docs/15 的 S6-E7 一行，补 R72 证据指针、gap 与 next_batch。
// 幂等：已有 jobs/r72-e7a-cause-age/ 就不重复追加。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const text = readFileSync(path, "utf8");
const lines = text.split(/\r?\n/);
const index = lines.findIndex((line) => line.startsWith("S6-E7,"));
if (index < 0) throw new Error("S6-E7 row not found");
const cells = lines[index].split(",");
if (cells.length !== 16) throw new Error(`expected 16 columns, got ${cells.length}`);

function add(column, entries) {
  const current = cells[column] ? cells[column].split(";") : [];
  for (const entry of entries) {
    if (!current.includes(entry)) current.push(entry);
  }
  cells[column] = current.join(";");
}

if (!cells[7].includes("jobs/r72-e7a-cause-age/")) {
  add(7, [
    "crates/app-api/src/state_view/demography.rs:79 内嵌 PeriodCauseRow",
    "crates/app-api/src/state_view/demography.rs:92 内嵌 PeriodView 追加 natural/unknown/missing/deaths_by_cause",
    "crates/app-api/src/state_view/demography.rs:284 内嵌 period_view 死因×年龄交叉",
    "crates/app-api/src/state_view/demography.rs:469 内嵌 is_natural_cause",
    "crates/app-api/src/state_view/mod.rs:3 R72 模块注记",
  ]);
  add(8, [
    "crates/app-api/src/state_view/demography.rs:820 内嵌单测 period_cross_tab_splits_causes_by_age_and_reports_natural_rate",
    "crates/app-api/src/state_view/demography.rs:887 内嵌单测 period_cross_tab_reconciles_unknown_cause_and_missing_age",
    "crates/app-api/src/state_view/demography.rs:927 内嵌单测 natural_cause_is_an_analysis_convention_not_a_medical_claim",
    "jobs/r72-e7a-cause-age/targeted-demography.txt",
    "jobs/r72-e7a-cause-age/test-app-api.txt",
  ]);
  add(9, [
    "jobs/r72-e7a-cause-age/cross.json",
    "jobs/r72-e7a-cause-age/aggregate.json",
    "jobs/r72-e7a-cause-age/summary.md",
    "jobs/r72-e7a-cause-age/cause-age.csv",
  ]);
  add(10, [
    "jobs/r72-e7a-cause-age/swiss-comparison.json",
    "jobs/r72-e7a-cause-age/swiss-comparison.md",
    "jobs/r72-e7a-cause-age/reference-weights.json",
  ]);
  cells[12] =
    "E7a 的 10 年矩阵与死因×年龄交叉已补（R72 自然 CDR 7.59‰ vs 瑞士 7.93‰，但 SMR 1.469、5–69 自然死亡近 0、75+ 为瑞士 1.8–2.4 倍），E7a 仍是 D2：缺真实年龄别死亡路径，不能靠合计率升 D3；E7e 仍 D2，缺年龄别 CFR/MMR/NMR 与真实疾病发生率";
  cells[13] = "R73 真实年龄别死亡路径（待用户裁定是否替换/混合命理寿元）";
  cells[14] = "2026-12-01";
  lines[index] = cells.join(",");
  writeFileSync(path, lines.join("\n"), "utf8");
  console.log("patched S6-E7");
} else {
  console.log("already patched");
}
