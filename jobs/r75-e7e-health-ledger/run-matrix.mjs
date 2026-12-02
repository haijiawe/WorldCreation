// R75：E7e 健康账本的十年多 seed 世界矩阵（当前默认，R73 真实年龄别死亡路径）。
//
// 两个臂：28 人 × 10 年（8 seed）与 1000 人 × 10 年（8 seed）。每个世界用 release
// `worldctl` 独立 `new` + 分年 `tick`，再读 `info.health` 与 `info.demography.period`；
// 所有世界目录写在 `.tmp/r75/`，不进入仓库。脚本只收集事实，不在客户端重算世界内部量。
import { spawn } from 'node:child_process';
import { mkdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';

const WORLDCTL = path.resolve('target/release/worldctl.exe');
const ROOT = path.resolve('.tmp/r75');
const OUT = path.resolve('jobs/r75-e7e-health-ledger/matrix.json');
const PROGRESS = path.resolve('jobs/r75-e7e-health-ledger/progress.json');
const CONCURRENCY = 8;
const CHUNK_TICKS = 8_760;

const arms = [
  { name: 'small-10y', beings: 28, ticks: 87_600, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
  { name: 'thousand-10y', beings: 1_000, ticks: 87_600, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
];

function run(args) {
  return new Promise((resolve) => {
    const started = Date.now();
    const child = spawn(WORLDCTL, args, { windowsHide: true });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (chunk) => (stdout += chunk));
    child.stderr.on('data', (chunk) => (stderr += chunk));
    child.on('close', (code) => resolve({ code, stdout, stderr, ms: Date.now() - started }));
  });
}

async function one(arm, seed) {
  const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });

  const created = await run([
    'new',
    '--world-dir', dir,
    '--seed', String(seed),
    '--archetype', 'realistic_earth',
    '--beings', String(arm.beings),
  ]);
  if (created.code !== 0) {
    return { arm: arm.name, seed, ok: false, stage: 'new', code: created.code, stderr: created.stderr };
  }

  let ticked_seconds = 0;
  for (let done = 0; done < arm.ticks; done += CHUNK_TICKS) {
    const step = Math.min(CHUNK_TICKS, arm.ticks - done);
    const ticked = await run(['tick', '--world-dir', dir, '--ticks', String(step)]);
    ticked_seconds += ticked.ms / 1000;
    if (ticked.code !== 0) {
      return {
        arm: arm.name,
        seed,
        ok: false,
        stage: `tick@${done}`,
        code: ticked.code,
        stderr: ticked.stderr,
      };
    }
    console.error(`${arm.name} seed=${seed} chunk ${done + step}/${arm.ticks} ok ${(ticked.ms / 1000).toFixed(1)}s`);
  }

  const info = await run(['info', '--world-dir', dir]);
  if (info.code !== 0) {
    return { arm: arm.name, seed, ok: false, stage: 'info', code: info.code, stderr: info.stderr };
  }
  let parsed;
  try {
    parsed = JSON.parse(info.stdout);
  } catch (error) {
    return { arm: arm.name, seed, ok: false, stage: 'info-json', stderr: String(error), stdout: info.stdout };
  }
  const period = parsed.demography?.period;
  const health = parsed.health;
  if (!period || !health) {
    return { arm: arm.name, seed, ok: false, stage: 'projection-missing', stdout: info.stdout };
  }

  const healthy =
    health.infections >= health.recoveries + health.seir_deaths &&
    health.infections - health.recoveries - health.seir_deaths === health.open_cases &&
    health.active_cases <= health.open_cases &&
    health.seir_deaths >= health.disease_deaths &&
    health.pending_disease_deaths <= health.seir_deaths &&
    health.age_missing_infections === 0 &&
    health.age_missing_deaths === 0;

  return {
    arm: arm.name,
    seed,
    ok: healthy,
    dir,
    ticks: Number(parsed.tick),
    starting_beings: arm.beings,
    alive: Number(parsed.alive_count),
    beings: Number(parsed.being_count),
    state_hash: parsed.state_hash,
    archive_records: Number(parsed.archive_records),
    archive_bytes: Number(parsed.archive_bytes),
    health,
    period: {
      person_years_x100: Number(period.person_years_x100),
      births: Number(period.births),
      deaths: Number(period.deaths),
      natural_deaths: Number(period.natural_deaths),
      unknown_death_causes: Number(period.unknown_death_causes),
      death_age_missing: Number(period.death_age_missing),
      birth_tick_inferred: Number(period.birth_tick_inferred),
      death_tick_missing: Number(period.death_tick_missing),
      deaths_by_cause: period.deaths_by_cause,
    },
    seconds: Number(ticked_seconds.toFixed(2)),
  };
}

async function pool(items, worker) {
  const results = new Array(items.length);
  let cursor = 0;
  let progress_chain = Promise.resolve();
  async function save_progress() {
    const snapshot = JSON.stringify({ results }, null, 2);
    progress_chain = progress_chain.then(() => writeFile(PROGRESS, snapshot, 'utf8'));
    await progress_chain;
  }
  async function lane() {
    while (true) {
      const index = cursor++;
      if (index >= items.length) return;
      results[index] = await worker(items[index]);
      await save_progress();
      console.error(`${index + 1}/${items.length} ${items[index].arm.name} seed=${items[index].seed}`);
    }
  }
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, items.length) }, lane));
  return results;
}

const jobs = arms.flatMap((arm) => arm.seeds.map((seed) => ({ arm, seed })));
await rm(ROOT, { recursive: true, force: true });
await mkdir(ROOT, { recursive: true });
await rm(PROGRESS, { force: true });

const rows = await pool(jobs, ({ arm, seed }) => one(arm, seed));
const ok = rows.filter((row) => row.ok).length;
const summary = { generated_at: new Date().toISOString(), arms, rows, ok, total: rows.length };
await writeFile(OUT, JSON.stringify(summary, null, 2), 'utf8');
console.log(JSON.stringify({ out: OUT, ok, total: rows.length }, null, 2));
