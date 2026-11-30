import { execFileSync } from 'node:child_process';

const exe = process.argv[2];
const world = process.argv[3];
let cursor = null;
const counts = new Map();
let total = 0;
let pages = 0;
do {
  const args = ['query', '--world-dir', world, '--view', 'event_feed', '--limit', '500'];
  if (cursor) args.push('--cursor', cursor);
  const out = execFileSync(exe, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  const json = JSON.parse(out.trim().split(/\r?\n/).at(-1));
  for (const row of json.rows) {
    counts.set(row.kind, (counts.get(row.kind) ?? 0) + 1);
    total += 1;
  }
  cursor = json.next_cursor;
  pages += 1;
} while (cursor && pages < 20);

const sorted = [...counts.entries()].sort((a, b) => b[1] - a[1]);
console.log(JSON.stringify({ total, pages, counts: Object.fromEntries(sorted) }, null, 2));
