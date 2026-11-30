// R25 真实 1000 人一年：统计出生数、死亡数与母亲生育时的年龄段。
// 用法：node jobs/r25-age-specific-fertility/summarize-births.mjs
import { execFileSync } from "node:child_process";

const exe = "target/release/worldctl.exe";
const dir = "jobs/r25-age-specific-fertility/world-1000";
let cursor = null;
const rows = [];
do {
  const args = ["query", "--world-dir", dir, "--view", "being_list", "--limit", "100"];
  if (cursor) args.push("--cursor", cursor);
  const page = JSON.parse(execFileSync(exe, args, { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }));
  rows.push(...page.rows);
  cursor = page.next_cursor;
} while (cursor);

const byId = new Map(rows.map((row) => [row.being_id, row]));
const mothers = rows.filter(
  (row) => row.birth && row.birth.mother_id && row.birth.birth_day >= 0,
);
const bands = {
  "15-19": 0,
  "20-24": 0,
  "25-29": 0,
  "30-34": 0,
  "35-39": 0,
  "40-44": 0,
  "45-49": 0,
  unknown: 0,
};
const ages = [];
for (const child of mothers) {
  const mother = byId.get(child.birth.mother_id);
  if (!mother || !mother.birth) {
    bands.unknown += 1;
    continue;
  }
  const age = Math.floor((child.birth.birth_day - mother.birth.birth_day) / 365);
  ages.push(age);
  if (age < 16) bands.unknown += 1;
  else if (age < 20) bands["15-19"] += 1;
  else if (age < 25) bands["20-24"] += 1;
  else if (age < 30) bands["25-29"] += 1;
  else if (age < 35) bands["30-34"] += 1;
  else if (age < 40) bands["35-39"] += 1;
  else if (age < 45) bands["40-44"] += 1;
  else if (age < 50) bands["45-49"] += 1;
  else bands.unknown += 1;
}
const dead = rows.filter((row) => !row.alive);
console.log(JSON.stringify({
  rows: rows.length,
  alive: rows.filter((row) => row.alive).length,
  dead: dead.length,
  births: mothers.length,
  mothersWithRecord: mothers.length - bands.unknown,
  motherAgeAtBirth: ages,
  motherBands: bands,
  deathsByLocation: dead.reduce((acc, row) => {
    acc[row.location_name] = (acc[row.location_name] ?? 0) + 1;
    return acc;
  }, {}),
}, null, 2));
