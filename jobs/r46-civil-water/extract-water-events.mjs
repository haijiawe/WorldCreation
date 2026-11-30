// 从 jobs/r46-civil-water/events-1000.txt 里抽出 water.transfer / water.shortage 两类事件，写成独立证据。
import fs from 'node:fs';

const raw = fs.readFileSync('jobs/r46-civil-water/events-1000.txt', 'utf8');
const jsonLine = raw.trim().split(/\r?\n/).filter((l) => l.startsWith('{')).pop();
const feed = JSON.parse(jsonLine);
const rows = feed.rows || [];

const transfers = rows.filter((r) => r.kind === 'water.transfer');
const shortages = rows.filter((r) => r.kind === 'water.shortage');

const lines = [];
lines.push(`# 1000 人世界（seed 20261129、tick 1000）最近 200 条事件里的水事件`);
lines.push('');
lines.push(`- 窗口内 water.transfer：${transfers.length} 条`);
lines.push(`- 窗口内 water.shortage：${shortages.length} 条`);
lines.push('');
lines.push('## water.transfer');
for (const t of transfers) {
  lines.push(`- tick ${t.tick} seq ${t.sequence} 受水 ${t.place_name}（${t.place_id}）summary=${t.summary}`);
}
lines.push('');
lines.push('## water.shortage');
for (const s of shortages) {
  lines.push(`- tick ${s.tick} seq ${s.sequence} 地点 ${s.place_name}（${s.place_id}）summary=${s.summary}`);
}

fs.writeFileSync('jobs/r46-civil-water/events-1000-water.txt', lines.join('\n') + '\n');
console.log(lines.join('\n'));
