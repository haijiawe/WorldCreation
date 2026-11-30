// R57：给 144 格审计 CSV 追加第 16 列 subcells，只填 S6-E7。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const lines = readFileSync(path, "utf8").trim().split(/\r?\n/);
if (lines.length !== 145) throw new Error(`expected 145 lines, got ${lines.length}`);

const header = lines[0].split(",");
if (header.includes("subcells")) {
  console.log("already has subcells; no-op");
  process.exit(0);
}
if (header.length !== 15) throw new Error(`expected 15 columns, got ${header.length}`);
header.push("subcells");

const subcells = {
  "S6-E7":
    "E7a 人口率:D2;E7b 命理寿命:D2;E7c 性别与祖德:D2;E7d 婚姻与家庭:D2;E7e 疾病与健康:D2",
};

const out = [header.join(",")];
for (const line of lines.slice(1)) {
  const fields = line.split(",");
  if (fields.length !== 15) {
    throw new Error(`${fields[0]}: expected 15 fields, got ${fields.length}`);
  }
  fields.push(subcells[fields[0]] ?? "");
  out.push(fields.join(","));
}

writeFileSync(path, out.join("\n") + "\n");
console.log(`wrote ${out.length - 1} cells, ${header.length} columns`);
