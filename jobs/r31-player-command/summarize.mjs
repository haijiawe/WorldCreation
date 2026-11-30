// 汇总 R31 证据文件里的每行 JSON：只打印定位所需的字段。
import { readFileSync } from "node:fs";

const file = process.argv[2];
const lines = readFileSync(file, "utf8").trim().split("\n");
for (const line of lines) {
  let doc;
  try {
    doc = JSON.parse(line);
  } catch {
    console.log("raw: " + line.slice(0, 160));
    continue;
  }
  const keep = {};
  for (const key of ["kind", "tick", "directive", "to_tick", "state_hash", "revision", "alive_count", "being_count", "generation", "accepted", "code", "hint", "command_id"]) {
    if (doc[key] !== undefined) keep[key] = doc[key];
  }
  console.log(JSON.stringify(keep));
}
