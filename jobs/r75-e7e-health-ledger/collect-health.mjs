import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const args = process.argv.slice(2);
const outIndex = args.indexOf('--out');
if (outIndex < 0 || !args[outIndex + 1]) {
  console.error('usage: node collect-health.mjs --out FILE WORLD_DIR...');
  process.exit(2);
}
const out = args[outIndex + 1];
const dirs = args.filter((_, index) => index !== outIndex && index !== outIndex + 1);
const worldctl = path.resolve('target/release/worldctl.exe');

const rows = [];
for (const dir of dirs) {
  if (!fs.existsSync(path.join(dir, 'world.sqlite'))) {
    rows.push({ world_dir: dir, ok: false, error: 'missing world.sqlite' });
    continue;
  }
  try {
    const raw = execFileSync(worldctl, ['info', '--world-dir', dir], {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      windowsHide: true,
    });
    const info = JSON.parse(raw);
    rows.push({
      world_dir: dir,
      ok: true,
      world_name: info.world_name,
      world_seed: info.world_seed,
      tick: info.tick,
      state_hash: info.state_hash,
      alive_count: info.alive_count,
      being_count: info.being_count,
      birth_records: info.birth_records,
      health: info.health,
      demography: {
        period: info.demography.period,
        deaths_by_cause: info.demography.deaths_by_cause,
      },
    });
  } catch (error) {
    rows.push({ world_dir: dir, ok: false, error: String(error) });
  }
}

fs.writeFileSync(out, `${JSON.stringify({ collected_at: new Date().toISOString(), rows }, null, 2)}\n`);
const ok = rows.filter((row) => row.ok).length;
console.log(`collected ${ok}/${rows.length} worlds -> ${out}`);
