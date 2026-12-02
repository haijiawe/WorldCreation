// R75：对两臂 seed 1 做 `worldctl replay --to 87,600`，并复核回放后的 HealthView 账本。
//
// `worldctl replay` 会从目标之前最近的保存重放最后一段（本矩阵为 78,840 → 87,600），
// 不是从创世重放 87,600 tick；结果里写清 baseline_tick 与 ticks_compared。
import { spawn } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';

const WORLDCTL = path.resolve('target/release/worldctl.exe');
const MATRIX = path.resolve('jobs/r75-e7e-health-ledger/matrix.json');
const OUT = path.resolve('jobs/r75-e7e-health-ledger/replay.json');
const LOG = path.resolve('jobs/r75-e7e-health-ledger/replay.txt');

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

function ledgerOf(health) {
  return {
    infections: health.infections,
    recoveries: health.recoveries,
    seir_deaths: health.seir_deaths,
    births: health.births,
    disease_deaths: health.disease_deaths,
    maternal_deaths: health.maternal_deaths,
    infant_deaths: health.infant_deaths,
    active_cases: health.active_cases,
    open_cases: health.open_cases,
    age_missing_infections: health.age_missing_infections,
    age_missing_deaths: health.age_missing_deaths,
    age_bands: health.age_bands,
  };
}

const matrix = JSON.parse(await readFile(MATRIX, 'utf8'));
const targets = ['small-10y', 'thousand-10y'].map((arm) => {
  const row = matrix.rows.find((item) => item.arm === arm && item.seed === 1);
  if (!row) throw new Error(`missing ${arm} seed 1`);
  return {
    arm,
    seed: 1,
    dir: row.dir,
    ticks: 87_600,
    expected_hash: row.state_hash,
    before: ledgerOf(row.health),
  };
});

const results = [];
for (const target of targets) {
  const replay = await run(['replay', '--world-dir', target.dir, '--to', String(target.ticks)]);
  let parsed = null;
  try {
    parsed = JSON.parse(replay.stdout);
  } catch {
    parsed = null;
  }
  const info = await run(['info', '--world-dir', target.dir]);
  let after = null;
  try {
    const infoJson = JSON.parse(info.stdout);
    after = ledgerOf(infoJson.health);
  } catch {
    after = null;
  }
  const ledger_same = after !== null && JSON.stringify(after) === JSON.stringify(target.before);
  const ok =
    replay.code === 0 &&
    parsed !== null &&
    parsed.first_divergence === null &&
    parsed.state_hash === target.expected_hash &&
    ledger_same;
  results.push({
    ...target,
    ok,
    code: replay.code,
    baseline_tick: parsed?.baseline_tick ?? null,
    ticks_compared: parsed?.ticks_compared ?? null,
    first_divergence: parsed ? parsed.first_divergence : 'unparsed',
    state_hash: parsed?.state_hash ?? null,
    ledger_same,
    after,
    stderr: replay.stderr,
    seconds: Number((replay.ms / 1000).toFixed(2)),
  });
}

await writeFile(OUT, JSON.stringify({ generated_at: new Date().toISOString(), results }, null, 2), 'utf8');
await writeFile(
  LOG,
  results
    .map(
      (r) =>
        `${r.arm} seed=${r.seed} code=${r.code} ok=${r.ok} baseline=${r.baseline_tick} ticks=${r.ticks_compared} divergence=${r.first_divergence} hash=${r.state_hash} ledger_same=${r.ledger_same} seconds=${r.seconds}\n${r.stderr}`,
    )
    .join('\n'),
  'utf8',
);
console.log(JSON.stringify({ out: OUT, results: results.map(({ after, ...rest }) => rest) }, null, 2));
