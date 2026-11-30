// 144 格审计表合规验证脚本（只读）。用法：node .tmp/verify-grid-audit.mjs
import { readFileSync, existsSync } from "node:fs";

const ROOT = process.cwd();
let pass = 0, fail = 0;
const results = [];
function check(id, ok, detail) {
  results.push({ id, ok, detail });
  ok ? pass++ : fail++;
  console.log(`[${ok ? "PASS" : "FAIL"}] ${id} ${detail}`);
}

// --- 0. 读取 §5.1 原文那一行 ---
const specLines = readFileSync(`${ROOT}/docs/14-execution-spec-v2.md`, "utf8").split(/\r?\n/);
// 按内容定位而不是按行号：docs/14 会随批次增删行，写死行号会让这条检查在
// 「文档加了 2 行」时假红——R6/R7b 收口时就撞过一次。
const specIndex = specLines.findIndex((l) => l.startsWith("cell_id,scale_id,scale,"));
const specHeader = specIndex >= 0 ? specLines[specIndex] : "";
const specCols = specHeader.split(",");
const subcellsIndex = specCols.indexOf("subcells");
check("0-spec-line", specCols.length === 16 && subcellsIndex === 15 && specHeader.startsWith("cell_id,scale_id,scale,"),
  `docs/14 §5.1 的 CSV 列定义 = "${specHeader}"（${specCols.length} 列，第 ${specIndex + 1} 行）`);

// --- 1. CSV 表头逐字等于原文 ---
const csvText = readFileSync(`${ROOT}/docs/15-144-grid-audit.csv`, "utf8");
const lines = csvText.replace(/\r\n/g, "\n").replace(/\n+$/, "").split("\n");
const header = lines[0];
check("1-header-verbatim", header === specHeader, header === specHeader ? "表头与 §5.1 原文逐字一致" : `不一致：${header}`);

const rows = lines.slice(1).map((l) => l.split(","));
check("1b-field-count", rows.every((r) => r.length === 16),
  `每行字段数：${[...new Set(rows.map((r) => r.length))].join("/")}（应为 16）`);

// --- 1c. subcells：只有 S6-E7 非空，格式 id 名称:等级，整格取最低子格 ---
const levelOrder = { D1: 1, D2: 2, D3: 3 };
const subBad = [];
let subRow = null;
for (const r of rows) {
  const value = r[subcellsIndex] ?? "";
  if (value === "") continue;
  if (r[0] !== "S6-E7") {
    subBad.push(`${r[0]} 不应有 subcells`);
    continue;
  }
  subRow = r;
  const parts = value.split(";");
  const ids = [];
  const levels = [];
  for (const part of parts) {
    const m = part.match(/^(E7[a-e]) ([^:]+):(D1|D2|D3)$/);
    if (!m) { subBad.push(`格式错误：${part}`); continue; }
    ids.push(m[1]);
    levels.push(levelOrder[m[3]]);
    if (m[1] === "E7a" && m[2] !== "人口率") subBad.push(`E7a 名称=${m[2]}`);
    if (m[1] === "E7b" && m[2] !== "命理寿命") subBad.push(`E7b 名称=${m[2]}`);
    if (m[1] === "E7c" && m[2] !== "性别与祖德") subBad.push(`E7c 名称=${m[2]}`);
    if (m[1] === "E7d" && m[2] !== "婚姻与家庭") subBad.push(`E7d 名称=${m[2]}`);
    if (m[1] === "E7e" && m[2] !== "疾病与健康") subBad.push(`E7e 名称=${m[2]}`);
  }
  const expectedIds = ["E7a", "E7b", "E7c", "E7d", "E7e"];
  if (ids.join(",") !== expectedIds.join(",")) subBad.push(`子格 id 应为 ${expectedIds.join(",")}，实得 ${ids.join(",")}`);
  if (levels.length && levelOrder[r[6]] !== Math.min(...levels)) {
    subBad.push(`整格 ${r[6]} 不是最低子格等级（子格 ${levels.map((n) => Object.keys(levelOrder).find((k) => levelOrder[k] === n)).join("/")}）`);
  }
}
if (!subRow) subBad.push("S6-E7 缺 subcells");
check("1c-subcells", subBad.length === 0,
  subBad.length ? subBad.slice(0, 8).join(" / ") : "只有 S6-E7 有 5 个子格，格式正确且整格 D2 = 最低子格等级");

// --- 2. 144 行，cell_id 覆盖 S0-E0 … S7-E17 ---
const expected = [];
for (let s = 0; s < 8; s++) for (let e = 0; e < 18; e++) expected.push(`S${s}-E${e}`);
const ids = rows.map((r) => r[0]);
const idSet = new Set(ids);
const missing = expected.filter((x) => !idSet.has(x));
const extra = ids.filter((x) => !expected.includes(x));
const dup = ids.filter((x, i) => ids.indexOf(x) !== i);
check("2-row-count", rows.length === 144, `数据行 ${rows.length}`);
check("2b-cell-coverage", missing.length === 0 && extra.length === 0 && dup.length === 0,
  missing.length || extra.length || dup.length
    ? `缺 ${missing.join(",") || "无"}；多 ${extra.join(",") || "无"}；重复 ${dup.join(",") || "无"}`
    : "144 个 cell_id 恰好覆盖 S0-E0 … S7-E17，无重复");

// --- 3. scale_id / scale / system_id / system / design_status 与设计矩阵逐格一致（含顺序）---
const mat = readFileSync(`${ROOT}/docs/design/world-engine-20261124/设计矩阵.csv`, "utf8")
  .replace(/\r\n/g, "\n").replace(/\n+$/, "").split("\n").slice(1).map((l) => l.split(","));
check("3-matrix-rows", mat.length === 144, `设计矩阵数据行 ${mat.length}`);
const mismatches = [];
for (let i = 0; i < Math.min(mat.length, rows.length); i++) {
  const m = mat[i], r = rows[i];
  if (m[0] !== r[1] || m[1] !== r[2] || m[2] !== r[3] || m[3] !== r[4] || m[4] !== r[5]) {
    mismatches.push(`行${i + 2} 矩阵[${m[0]},${m[1]},${m[2]},${m[3]},${m[4]}] vs CSV[${r[1]},${r[2]},${r[3]},${r[4]},${r[5]}]`);
  }
}
check("3b-matrix-aligned", mismatches.length === 0,
  mismatches.length ? mismatches.slice(0, 5).join(" / ") : "144 格 scale_id/scale/system_id/system/design_status 与设计矩阵逐行逐字一致");

// --- 4. project_level 取值域 ---
const levels = rows.map((r) => r[6]);
const allowed = new Set(["N/A", "D1", "D2", "D3"]);
const illegal = [...new Set(levels.filter((l) => !allowed.has(l)))];
const que = levels.filter((l) => l === "缺");
const dist = {};
for (const l of levels) dist[l] = (dist[l] || 0) + 1;
check("4-level-domain", illegal.length === 0, `project_level 取值集合 = {${Object.keys(dist).sort().join(", ")}}，越界值：${illegal.join(",") || "无"}`);
check("4b-no-que", que.length === 0, `「缺」出现 ${que.length} 次（必须为 0）`);

// --- 5. 五个证据列无空格子 ---
const EVID = [7, 8, 9, 10, 11];
const emptyCells = [];
for (const r of rows) for (const i of EVID) if (!r[i] || r[i].trim() === "") emptyCells.push(`${r[0]}#${i}`);
check("5-evidence-no-empty", emptyCells.length === 0,
  emptyCells.length ? emptyCells.slice(0, 8).join(",") : "code/test/data/calibration/replay 五列全部非空（缺证据的写 none）");

// --- 6. code_evidence / test_evidence 中每个 文件:行 真实存在且行号在范围内 ---
const fileLineCache = new Map();
function totalLines(p) {
  if (!existsSync(`${ROOT}/${p}`)) return null;
  if (!fileLineCache.has(p)) fileLineCache.set(p, readFileSync(`${ROOT}/${p}`, "utf8").split(/\r?\n/).length);
  return fileLineCache.get(p);
}
const badRefs = [];
let refCount = 0;
for (const r of rows) {
  for (const [colName, idx] of [["code_evidence", 7], ["test_evidence", 8]]) {
    const v = r[idx];
    if (!v || v === "none") continue;
    for (const part of v.split(";")) {
      const seg = part.trim().split(/\s+/)[0]; // 去掉测试名后缀
      const m = seg.match(/^(.*):(\d+)$/);
      if (!m) { badRefs.push(`${r[0]} ${colName} 无行号：${seg}`); continue; }
      refCount++;
      const tot = totalLines(m[1]);
      if (tot === null) badRefs.push(`${r[0]} ${colName} 文件不存在：${m[1]}`);
      else if (+m[2] < 1 || +m[2] > tot) badRefs.push(`${r[0]} ${colName} 行号越界：${seg}（共 ${tot} 行）`);
    }
  }
}
check("6-evidence-paths", badRefs.length === 0,
  badRefs.length ? badRefs.slice(0, 6).join(" / ") : `${refCount} 处 文件:行 全部存在且行号在范围内`);

// --- 7. D3 证据包（R41 起 D3 允许 >0；旧「D3=0」口径已废，改成更严格的证据检查）---
// 旧检查要求 D3 格数必须为 0，这与 R41 正式把 S6-E3 判 D3 的裁定冲突；但也不能简单删掉。
// 新检查要求每个 D3 格的 code/test/data/calibration/replay 五列都不得为 none，
// 即「升 D3 必须带全证据包」，比旧断言更严格。
const d3Rows = rows.filter((r) => r[6] === "D3");
const d3Bad = [];
for (const r of d3Rows) {
  for (const [colName, idx] of [["code", 7], ["test", 8], ["data", 9], ["calibration", 10], ["replay", 11]]) {
    if (!r[idx] || r[idx].trim() === "none") d3Bad.push(`${r[0]} 缺 ${colName}`);
  }
}
check("7-d3-evidence", d3Bad.length === 0,
  d3Bad.length
    ? d3Bad.slice(0, 8).join(" / ")
    : `D3 格 ${d3Rows.length} 个（${d3Rows.map((r) => r[0]).join(",") || "无"}），五列证据均非 none`);

// --- 8. gap 无空话 ---
const EMPTY_TALK = ["待完善", "待补充", "TBD", "tbd", "待定", "暂无", "TODO"];
const badGaps = [];
for (const r of rows) {
  const g = r[12] || "";
  const hit = EMPTY_TALK.filter((w) => g.includes(w));
  if (g.trim() === "") badGaps.push(`${r[0]} gap 为空`);
  else if (hit.length) badGaps.push(`${r[0]} gap 含空话 ${hit.join("/")}`);
}
check("8-gap-actionable", badGaps.length === 0,
  badGaps.length ? badGaps.slice(0, 6).join(" / ") : "144 个 gap 均非空且不含「待完善」类空话");

// --- 补充：N/A 格与设计包 N/A 一一对应 ---
const naMismatch = [];
for (let i = 0; i < rows.length; i++) {
  const dsN = rows[i][5] === "N/A", lvlN = rows[i][6] === "N/A";
  if (dsN !== lvlN) naMismatch.push(`${rows[i][0]} design_status=${rows[i][5]} project_level=${rows[i][6]}`);
}
check("9-na-consistent", naMismatch.length === 0,
  naMismatch.length ? naMismatch.join(" / ") : "design_status=N/A 的 44 格正好对应 project_level=N/A 的 44 格");

// --- 补充：没有代码证据却判 D2/D3 的格 ---
const overclaim = rows.filter((r) => r[7] === "none" && (r[6] === "D2" || r[6] === "D3"));
check("10-no-overclaim", overclaim.length === 0,
  overclaim.length ? overclaim.map((r) => r[0]).join(",") : "无「没有 code_evidence 却判 D2/D3」的格");

console.log(`\nproject_level 分布：${JSON.stringify(dist)}`);
console.log(`\n合计：PASS ${pass} / FAIL ${fail}`);
process.exit(fail === 0 ? 0 : 1);
