// R71 续跑：从 `.tmp/r71/` 已有快照接着推进到 87,600 tick。
//
// 用途：一次性长跑被宿主时限截断时，不重跑已保存的年份。已完成的 28 人世界只读 `info`；
// 未完成的千人世界从当前 tick 继续，每段最多 8,760 tick。输出覆盖 summary.json。
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r71");
const OUT = path.resolve("jobs/r71-e7a-10y/summary.json");
const PROGRESS = path.resolve("jobs/r71-e7a-10y/resume-progress.json");
const CONCURRENCY = 8;
const CHUNK_TICKS = 8_760;

const arms = [
  { name: "small-10y", beings: 28, ticks: 87_600, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
  { name: "thousand-10y", beings: 1_000, ticks: 87_600, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
];

function run(args) {
  return new Promise((resolve) => {
    const started = Date.now();
    const child = spawn(WORLDCTL, args, { windowsHide: true });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    child.on("close", (code) => resolve({ code, stdout, stderr, ms: Date.now() - started }));
  });
}

async function read_info(dir) {
  const info = await run(["info", "--world-dir", dir]);
  if (info.code !== 0) return { info, parsed: null };
  try {
    return { info, parsed: JSON.parse(info.stdout) };
  } catch {
    return { info, parsed: null };
  }
}

async function one(arm, seed) {
  const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
  await mkdir(dir, { recursive: true });
  let { info, parsed } = await read_info(dir);
  if (!parsed) {
    const created = await run([
      "new",
      "--world-dir",
      dir,
      "--seed",
      String(seed),
      "--archetype",
      "realistic_earth",
      "--beings",
      String(arm.beings),
    ]);
    if (created.code !== 0) {
      return { arm: arm.name, seed, ok: false, stage: "new", code: created.code, stderr: created.stderr };
    }
    ({ info, parsed } = await read_info(dir));
    if (!parsed) {
      return { arm: arm.name, seed, ok: false, stage: "info-after-new", code: info.code, stderr: info.stderr };
    }
  }

  const resumed_from_tick = Number(parsed.tick);
  let tick = resumed_from_tick;
  let seconds = 0;
  while (tick < arm.ticks) {
    const step = Math.min(CHUNK_TICKS, arm.ticks - tick);
    const ticked = await run(["tick", "--world-dir", dir, "--ticks", String(step)]);
    seconds += ticked.ms / 1000;
    if (ticked.code !== 0) {
      return {
        arm: arm.name,
        seed,
        ok: false,
        stage: `tick@${tick}`,
        code: ticked.code,
        stderr: ticked.stderr,
      };
    }
    tick += step;
    console.error(`${arm.name} seed=${seed} resumed ${tick}/${arm.ticks} ${((ticked.ms / 1000).toFixed(1))}s`);
  }

  ({ info, parsed } = await read_info(dir));
  if (!parsed) {
    return { arm: arm.name, seed, ok: false, stage: "info-final", code: info.code, stderr: info.stderr };
  }
  const period = parsed.demography?.period;
  if (!period) {
    return { arm: arm.name, seed, ok: false, stage: "period-missing", stdout: info.stdout };
  }

  const beings = Number(parsed.being_count);
  const alive = Number(parsed.alive_count);
  const births = Number(period.births);
  const deaths = Number(period.deaths);
  const expected_births = beings - arm.beings;
  const expected_deaths = arm.beings + births - alive;
  const reconciled = births === expected_births && deaths === expected_deaths;
  const period_clean =
    Number(period.birth_tick_inferred) === 0 && Number(period.death_tick_missing) === 0;

  return {
    arm: arm.name,
    seed,
    ok: reconciled && period_clean,
    dir,
    ticks: Number(parsed.tick),
    resumed_from_tick,
    starting_beings: arm.beings,
    alive,
    beings,
    births,
    deaths,
    expected_births,
    expected_deaths,
    reconciled,
    period_clean,
    birth_records: Number(parsed.birth_records),
    newborns_by_sex: parsed.newborns_by_sex,
    events: Number(parsed.event_count),
    archive_records: Number(parsed.archive_records),
    archive_bytes: Number(parsed.archive_bytes),
    state_hash: parsed.state_hash,
    person_years_x100: Number(period.person_years_x100),
    cbr_per_1000_x100: Number(period.cbr_per_1000_x100),
    cdr_per_1000_x100: Number(period.cdr_per_1000_x100),
    birth_tick_inferred: Number(period.birth_tick_inferred),
    death_tick_missing: Number(period.death_tick_missing),
    age_bands: period.age_bands,
    seconds: Number(seconds.toFixed(2)),
  };
}

async function pool(items, worker) {
  const results = new Array(items.length);
  let cursor = 0;
  let chain = Promise.resolve();
  async function save_progress() {
    const snapshot = JSON.stringify({ results }, null, 2);
    chain = chain.then(() => writeFile(PROGRESS, snapshot, "utf8"));
    await chain;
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
const rows = await pool(jobs, ({ arm, seed }) => one(arm, seed));
const ok = rows.filter((row) => row.ok).length;
const summary = { generated_at: new Date().toISOString(), resumed: true, arms, rows, ok, total: rows.length };
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok, total: rows.length }, null, 2));
