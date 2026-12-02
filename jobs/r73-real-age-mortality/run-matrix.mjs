// R73：默认真实年龄别死亡路径的三年多 seed 矩阵。
//
// 与 R71 同一组臂（28 人 / 1000 人 × 8 seed），但跑的是 R73 的默认
// `AgingSystem::new()`（UN WPP 2024 瑞士 22 段年龄别表），不是命理寿元。
// 每个世界独立 `new` + 分 3 段 `tick`（每段一年），目录写在 `.tmp/r73/`；
// 脚本只收集 `worldctl info` 的事实，不在客户端重算世界内部量。
//
// 为什么是 3 年而不是 R71 的 10 年：本机保存锁在 4 并发下把每个 1 年段拖到
// 数分钟，16 个 10 年世界会超过一次工作会话；3 年矩阵已能覆盖“默认路径是否
// 还有 Fate/是否在 5–39 岁产生自然死亡/老年段是否仍异常放大”三个判据。10 年
// 命理基线仍由 R71 保存，R73 不覆盖它。
//
// 支持续跑：已经到 26,280 tick 且能读出 `demography.period` 的世界直接复用；
// 未完成的世界从当前 tick 继续，不删除目录。用法（仓库根目录）：
//   node jobs/r73-real-age-mortality/run-matrix.mjs
import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r73");
const OUT = path.resolve("jobs/r73-real-age-mortality/matrix.json");
const PROGRESS = path.resolve("jobs/r73-real-age-mortality/progress.json");
const CONCURRENCY = Number(process.env.R73_CONCURRENCY || 4);
const CHUNK_TICKS = 8_760;
const TARGET_TICKS = 26_280;

const arms = [
  { name: "small-10y", beings: 28, ticks: TARGET_TICKS, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
  { name: "thousand-10y", beings: 1_000, ticks: TARGET_TICKS, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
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

async function readInfo(dir) {
  const info = await run(["info", "--world-dir", dir]);
  if (info.code !== 0) return { error: `info exit ${info.code}: ${info.stderr.trim()}` };
  try {
    return { parsed: JSON.parse(info.stdout) };
  } catch (error) {
    return { error: `info json: ${String(error)}` };
  }
}

function parsePeriod(parsed, arm) {
  const period = parsed.demography?.period;
  if (!period) return { error: "demography.period missing" };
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
    ok: reconciled && period_clean,
    parsed,
    period,
    beings,
    alive,
    births,
    deaths,
    expected_births,
    expected_deaths,
    reconciled,
    period_clean,
  };
}

async function one(arm, seed) {
  const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
  await mkdir(dir, { recursive: true });

  // 续跑：已经到目标 tick 且 info 能读出完整 period，就直接复用。
  const existing = await readInfo(dir);
  if (existing.parsed && Number(existing.parsed.tick) >= arm.ticks) {
    const parsed = parsePeriod(existing.parsed, arm);
    if (!parsed.error && parsed.ok) {
      return rowOf(arm, seed, dir, parsed, 0, "reused");
    }
  }

  let startTick = existing.parsed ? Number(existing.parsed.tick) : 0;
  if (!existing.parsed || startTick === 0) {
    // 目录可能只有半截；只有 tick 0 且 state_hash 可读才继续用，否则重建。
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
    startTick = 0;
  }

  let ticked_seconds = 0;
  for (let done = startTick; done < arm.ticks; done += CHUNK_TICKS) {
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
    console.error(
      `${arm.name} seed=${seed} chunk ${done + step}/${arm.ticks} ok ${(ticked.ms / 1000).toFixed(1)}s`,
    );
  }

  const info = await readInfo(dir);
  if (info.error) {
    return { arm: arm.name, seed, ok: false, stage: "info", stderr: info.error };
  }
  const parsed = parsePeriod(info.parsed, arm);
  if (parsed.error) {
    return { arm: arm.name, seed, ok: false, stage: "period", stderr: parsed.error };
  }
  return rowOf(arm, seed, dir, parsed, ticked_seconds, "ticked");
}

function rowOf(arm, seed, dir, parsed, ticked_seconds, mode) {
  const p = parsed.period;
  return {
    arm: arm.name,
    seed,
    ok: parsed.ok,
    mode,
    dir,
    ticks: Number(parsed.parsed.tick),
    starting_beings: arm.beings,
    alive: parsed.alive,
    beings: parsed.beings,
    births: parsed.births,
    deaths: parsed.deaths,
    expected_births: parsed.expected_births,
    expected_deaths: parsed.expected_deaths,
    reconciled: parsed.reconciled,
    period_clean: parsed.period_clean,
    birth_records: Number(parsed.parsed.birth_records),
    newborns_by_sex: parsed.parsed.newborns_by_sex,
    events: Number(parsed.parsed.event_count),
    archive_records: Number(parsed.parsed.archive_records),
    archive_bytes: Number(parsed.parsed.archive_bytes),
    state_hash: parsed.parsed.state_hash,
    person_years_x100: Number(p.person_years_x100),
    cbr_per_1000_x100: Number(p.cbr_per_1000_x100),
    cdr_per_1000_x100: Number(p.cdr_per_1000_x100),
    natural_deaths: Number(p.natural_deaths),
    natural_cdr_per_1000_x100: Number(p.natural_cdr_per_1000_x100),
    birth_tick_inferred: Number(p.birth_tick_inferred),
    death_tick_missing: Number(p.death_tick_missing),
    unknown_death_causes: Number(p.unknown_death_causes),
    death_age_missing: Number(p.death_age_missing),
    age_bands: p.age_bands,
    deaths_by_cause: p.deaths_by_cause,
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
await mkdir(ROOT, { recursive: true });

// 复用上次 progress 里的成功行，避免续跑时重复 info。
let previous = new Map();
try {
  const old = JSON.parse(await readFile(PROGRESS, "utf8"));
  for (const row of old.results || []) {
    if (row && row.ok) previous.set(`${row.arm}-${row.seed}`, row);
  }
} catch {}

const rows = await pool(jobs, async ({ arm, seed }) => {
  const key = `${arm.name}-${seed}`;
  if (previous.has(key)) return previous.get(key);
  return one(arm, seed);
});
const ok = rows.filter((row) => row.ok).length;
const summary = {
  generated_at: new Date().toISOString(),
  model: "realistic_age_specific_un_wpp_2024_switzerland",
  target_ticks: TARGET_TICKS,
  arms,
  rows,
  ok,
  total: rows.length,
};
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok, total: rows.length }, null, 2));
