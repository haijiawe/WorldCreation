import fs from 'node:fs';
const text = fs.readFileSync('jobs/r62-command-log-atomic-segments/test-all.txt', 'utf8');
const re = /test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) filtered out/g;
let sections = 0, passed = 0, failed = 0, ignored = 0, filtered = 0;
for (const match of text.matchAll(re)) {
  sections += 1;
  passed += Number(match[1]);
  failed += Number(match[2]);
  ignored += Number(match[3]);
  filtered += Number(match[4]);
}
console.log({ sections, passed, failed, ignored, filtered });
