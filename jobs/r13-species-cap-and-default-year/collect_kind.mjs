import { execFileSync } from 'node:child_process';

const exe = process.argv[2];
const world = process.argv[3];
const kindFilter = process.argv[4] ?? 'being.died';
let cursor = null;
const rows = [];
let total = 0;
let pages = 0;
do {
  const args = ['query', '--world-dir', world, '--view', 'event_feed', '--limit', '500'];
  if (cursor) args.push('--cursor', cursor);
  const out = execFileSync(exe, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
  const json = JSON.parse(out.trim().split(/\r?\n/).at(-1));
  for (const row of json.rows) {
    total += 1;
    if (row.kind === kindFilter) rows.push(row);
  }
  cursor = json.next_cursor;
  pages += 1;
} while (cursor && pages < 200);
console.log(JSON.stringify({ total, pages, matched: rows.length, rows }, null, 2));
