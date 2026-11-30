// R58：校验宇宙层终局台账的结构与统计。
import { readFileSync } from "node:fs";

const lines = readFileSync("jobs/r58-universe-grid-ledger/universe-ledger.csv", "utf8")
  .trim().split(/\r?\n/);
const header = lines[0].split(",");
const rows = lines.slice(1).map((line) => line.split(","));
let pass = 0;
let fail = 0;
function check(id, ok, detail) {
  console.log(`[${ok ? "PASS" : "FAIL"}] ${id} ${detail}`);
  ok ? pass++ : fail++;
}

check("1-columns", header.length === 16, `${header.length} 列`);
check("2-rows", rows.length === 108, `${rows.length} 行`);
check("3-width", rows.every((r) => r.length === 16), `字段数 ${[...new Set(rows.map((r) => r.length))].join("/")}`);

const expected = [];
for (let s = 0; s <= 5; s++) for (let e = 0; e < 18; e++) expected.push(`S${s}-E${e}`);
const ids = rows.map((r) => r[0]);
const missing = expected.filter((x) => !ids.includes(x));
const extra = ids.filter((x) => !expected.includes(x));
const dup = ids.filter((x, i) => ids.indexOf(x) !== i);
check("4-coverage", !missing.length && !extra.length && !dup.length,
  missing.length || extra.length || dup.length
    ? `缺 ${missing.join(",")} 多 ${extra.join(",")} 重 ${dup.join(",")}`
    : "S0-E0 … S5-E17 恰好 108 格");

const levels = Object.fromEntries(["D1", "D2", "N/A"].map((k) => [k, rows.filter((r) => r[6] === k).length]));
check("5-levels", levels.D1 === 57 && levels.D2 === 7 && levels["N/A"] === 44,
  `D1=${levels.D1} D2=${levels.D2} N/A=${levels["N/A"]}`);

const d2 = rows.filter((r) => r[6] === "D2").map((r) => r[0]).sort();
const expectedD2 = ["S0-E13", "S1-E13", "S2-E13", "S3-E13", "S4-E13", "S5-E13", "S5-E9"].sort();
check("6-d2-ids", d2.join(",") === expectedD2.join(","), d2.join(","));

const badDisposition = rows.filter((r) => {
  if (r[6] === "N/A") return !r[7].startsWith("N/A");
  if (r[6] === "D1") return !r[7].startsWith("保持 D1");
  if (r[6] === "D2") return !r[7].startsWith("保持 D2");
  return true;
});
check("7-disposition", badDisposition.length === 0,
  badDisposition.length ? badDisposition.slice(0, 5).map((r) => `${r[0]}=${r[7]}`).join(" / ") : "等级与 disposition 一致");

const empty = [];
for (const r of rows) for (let i = 0; i < 16; i++) if (!r[i] || !r[i].trim()) empty.push(`${r[0]}#${i}`);
check("8-no-empty", empty.length === 0, empty.length ? empty.slice(0, 8).join(",") : "16 列全部非空");

const noTrigger = rows.filter((r) => !r[10] || !r[11]);
check("9-trigger-action", noTrigger.length === 0, noTrigger.length ? noTrigger.slice(0, 5).map((r) => r[0]).join(",") : "每格都有 trigger 与 next_action");

console.log(`\n合计：PASS ${pass} / FAIL ${fail}`);
process.exitCode = fail ? 1 : 0;
