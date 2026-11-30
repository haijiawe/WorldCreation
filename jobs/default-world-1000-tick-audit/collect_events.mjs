// 收集默认世界 1,000 tick 的全部事件并统计 kind。只读 CLI，不写世界。
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const world = process.argv[2];
const out = process.argv[3];
const binary = process.env.WORLDCTL_BIN ?? join("target", "debug", "worldctl.exe");

const rows = [];
let cursor = null;
let pages = 0;
for (;;) {
  const args = ["query", "--world-dir", world, "--view", "event_feed", "--limit", "500"];
  if (cursor) args.push("--cursor", cursor);
  const raw = execFileSync(binary, args, { encoding: "utf8" });
  const page = JSON.parse(raw.trim());
  rows.push(...page.rows);
  pages += 1;
  cursor = page.next_cursor;
  if (!cursor) break;
}

const kinds = {};
for (const row of rows) kinds[row.kind] = (kinds[row.kind] ?? 0) + 1;
const ticks = rows.map((row) => Number(row.tick));
const summary = {
  pages,
  events: rows.length,
  min_tick: Math.min(...ticks),
  max_tick: Math.max(...ticks),
  kinds,
};
writeFileSync(out, `${JSON.stringify({ summary, rows }, null, 2)}\n`);
console.log(JSON.stringify(summary));
