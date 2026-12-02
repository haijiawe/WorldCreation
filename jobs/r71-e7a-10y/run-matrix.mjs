// R71：S6-E7a 十年多 seed 矩阵。
//
// 两个臂：28 人 × 10 年（8 seed）与 1000 人 × 10 年（8 seed）。每个世界用 release
// `worldctl` 独立 `new` + `tick`，再读 `info` 的 `demography.period`；所有世界目录写在
// `.tmp/r71/`，不进入仓库。脚本只收集事实，不在客户端重算世界内部量。
//
// 用法（仓库根目录）：node jobs/r71-e7a-10y/run-matrix.mjs
import { spawn } from "node:child_process";
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r71");
const OUT = path.resolve("jobs/r71-e7a-10y/summary.json");
const PROGRESS = path.resolve("jobs/r71-e7a-10y/progress.json");
const CONCURRENCY = 8;
const CHUNK_TICKS = 8_760; // 一年一段；十年世界分 10 段推进并保存，避免单进程长跑撞宿主时限。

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

async function one(arm, seed) {
  const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });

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

  let ticked_seconds = 0;
  for (let done = 0; done < arm.ticks; done += CHUNK_TICKS) {
    const step = Math.min(CHUNK_TICKS, arm.ticks - done);
    const ticked = await run(["tick", "--world-dir", dir, "--ticks", String(step)]);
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
    console.error(`${arm.name} seed=${seed} chunk ${done + step}/${arm.ticks} ok ${((ticked.ms / 1000).toFixed(1))}s`);
  }

  const info = await run(["info", "--world-dir", dir]);
  if (info.code !== 0) {
    return { arm: arm.name, seed, ok: false, stage: "info", code: info.code, stderr: info.stderr };
  }
  let parsed;
  try {
    parsed = JSON.parse(info.stdout);
  } catch (error) {
    return { arm: arm.name, seed, ok: false, stage: "info-json", stderr: String(error), stdout: info.stdout };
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
    seconds: Number(ticked_seconds.toFixed(2)),
  };
}

async function pool(items, worker) {
  const results = new Array(items.length);
  let cursor = 0;
  let progress_chain = Promise.resolve();
  async function save_progress() {
    const snapshot = JSON.stringify({ results }, null, 2);
    progress_chain = progress_chain.then(() => writeFile(PROGRESS, snapshot, "utf8"));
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
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok, total: rows.length }, null, 2));
