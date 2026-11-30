// 统计全量门禁：段数（test result 行）、passed、ignored、filtered，以及是否有失败。
import { readFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "jobs", "r50-mod-sandbox", "test-all-final.txt");
const text = readFileSync(path, "utf8");
const lines = text.split(/\r?\n/);

let suites = 0;
let passed = 0;
let failed = 0;
let ignored = 0;
let filtered = 0;
for (const line of lines) {
  const match = line.match(
    /^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out/,
  );
  if (match === null) continue;
  suites += 1;
  passed += Number(match[2]);
  failed += Number(match[3]);
  ignored += Number(match[4]);
  filtered += Number(match[6]);
}

console.log(`suites=${suites} passed=${passed} failed=${failed} ignored=${ignored} filtered=${filtered}`);
if (failed !== 0) process.exitCode = 1;
