// 读取 being_list 的所有分页，统计 R26 千人世界的出生户号分布。
import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";

const worldDir = process.argv[2];
const limit = process.argv[3] ?? "100";
const rows = [];
let cursor = null;
let pages = 0;

do {
  const args = [
    "query",
    "--world-dir",
    worldDir,
    "--view",
    "being_list",
    "--limit",
    limit,
  ];
  if (cursor !== null) args.push("--cursor", cursor);
  const result = spawnSync("target/release/worldctl.exe", args, {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.status !== 0) {
    console.error(result.stderr);
    process.exit(result.status ?? 1);
  }
  const page = JSON.parse(result.stdout.trim());
  rows.push(...page.rows);
  cursor = page.next_cursor;
  pages += 1;
  if (pages > 20) throw new Error("too many pages");
} while (cursor !== null);

const householdCounts = new Map();
for (const row of rows) {
  const id = row.birth?.household_id ?? 0;
  householdCounts.set(id, (householdCounts.get(id) ?? 0) + 1);
}
const households = [...householdCounts.keys()].filter((id) => id !== 0).sort((a, b) => a - b);

const summary = {
  rows: rows.length,
  pages,
  household_count: households.length,
  min_household: households[0] ?? null,
  max_household: households.at(-1) ?? null,
  members_min: Math.min(...households.map((id) => householdCounts.get(id))),
  members_max: Math.max(...households.map((id) => householdCounts.get(id))),
  rows_with_summary: rows.filter((row) => row.birth?.household).length,
  rows_without_household: rows.filter((row) => (row.birth?.household_id ?? 0) === 0).length,
};
writeFileSync("jobs/r26-household-entity/households-1000.json", JSON.stringify(summary, null, 2) + "\n");
console.log(JSON.stringify(summary));
