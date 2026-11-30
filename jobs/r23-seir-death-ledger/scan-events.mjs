// 扫描 worldctl event_feed 全部分页，统计事件种类与 R23 关心的死亡链。
// 用法：node jobs/r23-seir-death-ledger/scan-events.mjs <world-dir> <out.json>
import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { resolve } from "node:path";

const worldDir = resolve(process.argv[2] ?? "jobs/r23-seir-death-ledger/world-28");
const outPath = resolve(process.argv[3] ?? "jobs/r23-seir-death-ledger/event-kinds.json");
const exe = resolve("target/debug/worldctl.exe");
const counts = Object.create(null);
const deaths = [];
let cursor = null;
let pages = 0;
let total = 0;

while (true) {
  const args = ["query", "--world-dir", worldDir, "--view", "event_feed", "--limit", "500"];
  if (cursor) args.push("--cursor", cursor);
  const run = spawnSync(exe, args, { encoding: "utf8", windowsHide: true });
  if (run.status !== 0) {
    throw new Error(`worldctl exited ${run.status}: ${run.stderr}`);
  }
  const line = run.stdout.trim();
  if (!line) throw new Error("empty stdout");
  const page = JSON.parse(line);
  pages += 1;
  for (const row of page.rows) {
    total += 1;
    counts[row.kind] = (counts[row.kind] ?? 0) + 1;
    if (row.kind === "seir.died" || row.kind === "being.died" || row.kind === "being.death_cause") {
      deaths.push({ kind: row.kind, tick: row.tick, sequence: row.sequence, subject: row.subject_id, summary: row.summary });
    }
  }
  cursor = page.next_cursor;
  if (!cursor) break;
}

writeFileSync(
  outPath,
  `${JSON.stringify({ world_dir: worldDir, pages, total, counts, deaths }, null, 2)}\n`,
  "utf8",
);
console.log(JSON.stringify({ pages, total, deaths: deaths.length, out: outPath }));
