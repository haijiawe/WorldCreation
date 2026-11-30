// R11c2 六臂重测：驱动已编译的 `census.exe`，每个臂的 stdout JSON 落到本 job 的 measured/。
// 用法：先 cargo build -p worldctl --bin census，再 node jobs/r11c2-rain-seasonality/measure_arms.mjs
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const root = process.cwd();
const binary = join(root, 'target', 'debug', process.platform === 'win32' ? 'census.exe' : 'census');
const outDir = join(root, 'jobs', 'r11c2-rain-seasonality', 'measured');
mkdirSync(outDir, { recursive: true });

const arms = {
  trade_off:   ['--trade', 'off', '--movement', 'off', '--forage', 'off', '--nature', 'off'],
  trade_on:    ['--trade', 'on', '--movement', 'off', '--forage', 'off', '--nature', 'off'],
  movement_on: ['--trade', 'on', '--movement', 'on', '--forage', 'off', '--nature', 'off'],
  world_live:  ['--trade', 'on', '--movement', 'on', '--forage', 'on', '--nature', 'off'],
  forage_only: ['--trade', 'on', '--movement', 'off', '--forage', 'on', '--nature', 'off'],
  nature_live: ['--trade', 'on', '--movement', 'on', '--forage', 'off', '--nature', 'on'],
};

for (const [name, extra] of Object.entries(arms)) {
  const raw = execFileSync(binary, [
    '--seed', '1', '--beings', '1000', '--ticks', '1000', '--spawn', 'even',
    '--archetype', 'realistic_earth', ...extra,
  ], { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 });
  const report = JSON.parse(raw.trim());
  writeFileSync(join(outDir, `${name}.json`), JSON.stringify(report, null, 2) + '\n');
  console.log(name, report.alive, report.births, report.deaths, report.state_hash.slice(0, 8));
}
