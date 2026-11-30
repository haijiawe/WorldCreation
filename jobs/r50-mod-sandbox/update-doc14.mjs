// 更新 docs/14 的三行基线（R49 → R50）。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "14-execution-spec-v2.md");
let text = readFileSync(path, "utf8");

const before1 = "R0–R49 主线批次已收口，最近一批为 2026-11-30 的 R49 种群结构与演替";
const after1 = "R0–R50 主线批次已收口，最近一批为 2026-11-30 的 R50 内容包格式与规则集编译";
if (!text.includes(before1)) throw new Error("第 3 行锚点没找到");
text = text.replace(before1, after1);

const before2 =
  "**207 段 / 4,047 passed / 9 ignored / 1 filtered**（2026-11-30 R49 全量实测；" +
  "R40 为 206 段 / 4,004，R43 新增 `command_replay` 2 条与 `input_log` 5 条，" +
  "R46 新增 `civil_water` 5 条，R47 新增文明法 9 条，R48 新增 `soil` 7 条，R49 新增 `ecology` 10 条）";
const after2 =
  "**207 段 / 4,067 passed / 9 ignored / 1 filtered**（2026-11-30 R50 全量实测；" +
  "R40 为 206 段 / 4,004，R43 新增 `command_replay` 2 条与 `input_log` 5 条，" +
  "R46 新增 `civil_water` 5 条，R47 新增文明法 9 条，R48 新增 `soil` 7 条，R49 新增 `ecology` 10 条，" +
  "R50 新增规则集编译 9 条、格式迁移 9 条与导入集成 2 条）";
if (!text.includes(before2)) throw new Error("第 4 行锚点没找到");
text = text.replace(before2, after2);

const before3 = "（为什么改、改哪些、R0–R49 批次与状态）";
const after3 = "（为什么改、改哪些、R0–R50 批次与状态）";
if (!text.includes(before3)) throw new Error("第 5 行锚点没找到");
text = text.replace(before3, after3);

writeFileSync(path, text, "utf8");
console.log("docs/14 updated");
