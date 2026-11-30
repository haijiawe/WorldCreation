// 修 CAP-127 行：表格里的裸 `|` 会多切一列，改成用斜杠分隔。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "06-feature-matrix.md");
const lines = readFileSync(path, "utf8").split("\n");
const index = lines.findIndex((line) => line.startsWith("| CAP-127 |"));
if (index === -1) throw new Error("找不到 CAP-127 行");

const before = "`content --action inspect|migrate|rules`";
const after = "`content --action inspect / migrate / rules` 三个动作";
if (!lines[index].includes(before)) throw new Error("找不到要改的片段");
lines[index] = lines[index].replace(before, after);
writeFileSync(path, lines.join("\n"), "utf8");

const pipes = (lines[index].match(/\|/g) ?? []).length;
console.log(`CAP-127 行第 ${index + 1} 行，管道符 ${pipes} 个`);
if (pipes !== 6) throw new Error("列数仍不对");
