// 汇总 `worldctl tick` 的逐 tick JSON 行：事件数与变更数各自求和，最后一行给末 tick。
import { readFileSync } from "node:fs";

const file = process.argv[2];
const lines = readFileSync(file, "utf8").split(/\r?\n/).filter((line) => line.trim());
let events = 0;
let mutations = 0;
let last = null;
for (const line of lines) {
  const row = JSON.parse(line);
  events += Number(row.events);
  mutations += Number(row.mutations);
  last = row;
}
console.log(JSON.stringify({ ticks: lines.length, events, mutations, last }, null, 0));
