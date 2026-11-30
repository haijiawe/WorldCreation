import { readFileSync } from "node:fs";

const lines = readFileSync("jobs/r27-family-v1/test-all.txt", "utf8").split(/\r?\n/);
let segments = 0;
let passed = 0;
let failed = 0;
let ignored = 0;
let filtered = 0;
for (const line of lines) {
  if (!line.startsWith("test result:")) continue;
  const numbers = line
    .split(" ")
    .filter((token) => token !== "" && Number.isFinite(Number(token)))
    .map(Number);
  if (numbers.length < 5) continue;
  segments += 1;
  passed += numbers[0];
  failed += numbers[1];
  ignored += numbers[2];
  filtered += numbers[4];
}
console.log(JSON.stringify({ segments, passed, failed, ignored, filtered }));
