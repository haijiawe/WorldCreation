// R58：从 docs/15 生成宇宙层终局台账（只读审计，不改 CSV 等级）。
import { readFileSync, writeFileSync } from "node:fs";

const src = readFileSync("docs/15-144-grid-audit.csv", "utf8").trim().split(/\r?\n/);
const header = src[0].split(",");
const col = (name) => header.indexOf(name);
const rows = src.slice(1).map((line, i) => ({ fields: line.split(","), line: i + 2 }));

const ID = col("cell_id");
const SCALE_ID = col("scale_id");
const SCALE = col("scale");
const SYSTEM_ID = col("system_id");
const SYSTEM = col("system");
const DESIGN = col("design_status");
const LEVEL = col("project_level");
const CODE = col("code_evidence");
const GAP = col("gap");

const explicitNoDo = new Set(["S2-E5", "S5-E5", "S5-E8"]);
const productSystems = new Set(["E12", "E14", "E15", "E16", "E17"]);

function pointers(value) {
  if (!value || value === "none") return "docs/15-144-grid-audit.csv";
  const out = [];
  for (const part of value.split(";")) {
    const seg = part.trim().split(/\s+/)[0];
    if (/^.*:\d+$/.test(seg)) out.push(seg);
    if (out.length === 2) break;
  }
  return out.length ? out.join(";") : "docs/15-144-grid-audit.csv";
}

function disposition(row) {
  const f = row.fields;
  const id = f[ID];
  const scale = f[SCALE_ID];
  const system = f[SYSTEM_ID];
  const level = f[LEVEL];

  if (level === "N/A") {
    return {
      disposition: "N/A·本尺度无该域",
      why: f[GAP].replace(/\s+/g, " ").slice(0, 96),
      trigger: "设计矩阵变更才重判",
      next: "不做",
    };
  }
  if (system === "E13") {
    return {
      disposition: "保持 D2·跨尺度能力",
      why: "运行/存档/网络是跨尺度通用能力；证据是全局验证，本尺度未单独复验；无语义回放与参数包冻结",
      trigger: "无；该能力本身变更才重评",
      next: "保持 D2",
    };
  }
  if (id === "S5-E9") {
    return {
      disposition: "保持 D2·行星水账",
      why: "已有取水/供水/漏损/缺口/进河道行星口径；缺行星聚合报表与电网；管径/压力/节点水头/拓扑明确不做",
      trigger: "无；水账口径变更才重评",
      next: "保持 D2",
    };
  }
  if (explicitNoDo.has(id)) {
    return {
      disposition: "保持 D1·明确不做",
      why: "设计上已明确不做；理由见 docs/15 的 gap（无数据/无载体/会破坏确定性）",
      trigger: "设计变更才重评",
      next: "不做",
    };
  }
  if (productSystems.has(system)) {
    return {
      disposition: "保持 D1·产品层",
      why: "交互/表现/验证/模组/合规属于产品与横切层；不是模拟系统，不因有卡片或字段升 D2",
      trigger: "产品侧明确立项",
      next: "保持 D1",
    };
  }
  if (scale === "S5") {
    return {
      disposition: "保持 D1·行星机制",
      why: "行星级机制未做；需要世界层状态与系统，R7b 目录与只读投影补不了",
      trigger: "世界层对应格先有需求",
      next: "保持 D1",
    };
  }
  return {
    disposition: "保持 D1·目录/参数事实",
    why: "R7b 只给只读目录/参数；不是状态化模拟，不写入 WorldState",
    trigger: "用户明确立项宇宙层内容",
    next: "保持 D1",
  };
}

const outHeader = [
  "cell_id",
  "scale_id",
  "scale",
  "system_id",
  "system",
  "design_status",
  "project_level",
  "disposition",
  "why",
  "evidence",
  "trigger",
  "next_action",
  "owner",
  "updated_on",
  "source_row",
  "notes",
];
const out = [outHeader.join(",")];

for (const row of rows) {
  const f = row.fields;
  if (!/^S[0-5]-/.test(f[ID])) continue;
  const d = disposition(row);
  const evidence = f[LEVEL] === "N/A" ? `docs/15-144-grid-audit.csv:${row.line}` : `${pointers(f[CODE])};docs/15-144-grid-audit.csv:${row.line}`;
  const fields = [
    f[ID],
    f[SCALE_ID],
    f[SCALE],
    f[SYSTEM_ID],
    f[SYSTEM],
    f[DESIGN],
    f[LEVEL],
    d.disposition,
    d.why,
    evidence,
    d.trigger,
    d.next,
    "dev-agent",
    "2026-11-30",
    String(row.line),
    "R58 终局台账",
  ];
  for (const value of fields) {
    if (value.includes(",") || value.includes('"')) throw new Error(`字段含逗号/引号：${value}`);
  }
  out.push(fields.join(","));
}

writeFileSync("jobs/r58-universe-grid-ledger/universe-ledger.csv", out.join("\n") + "\n");

const counts = {};
for (const line of out.slice(1)) {
  const f = line.split(",");
  const key = `${f[6]}|${f[7]}`;
  counts[key] = (counts[key] || 0) + 1;
}
console.log(`rows=${out.length - 1}`);
for (const [key, n] of Object.entries(counts).sort()) console.log(`${key}=${n}`);
