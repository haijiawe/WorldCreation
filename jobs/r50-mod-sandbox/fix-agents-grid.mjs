// 修：R49 段的历史数字应保留 D1 69 / D2 30，只有 R50 段是 67/32。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "AGENTS.md");
let text = readFileSync(path, "utf8");

const before = "把 `S6-E5`/`S7-E5` 升 D2，144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**";
const after = "把 `S6-E5`/`S7-E5` 升 D2，144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**";
if (!text.includes(before)) throw new Error("R49 段锚点没找到");
text = text.replace(before, after);
writeFileSync(path, text, "utf8");

const check = text.split("144 格变为").map((part) => part.slice(0, 50).split("：")[0]);
console.log("144 格出现次数", check.length - 1);
for (const part of check.slice(1)) console.log(" -", part.trim());
