// R66：S6-E7a 多 seed / 多年人口率回放矩阵。
//
// 两个臂：28 人 × 3 年（16 个 seed 中的 8 个）与 1000 人 × 1 年（8 个 seed）。
// 每个世界用 release `worldctl` 独立 `new` + `tick`，再读 `info` 汇总；所有世界目录
// 写在 `.tmp/r66/`，不进入仓库。脚本只收集事实，不在客户端计算世界内部量。
//
// 用法（仓库根目录）：node jobs/r66-e7a-multiseed/run-matrix.mjs
import { spawn } from "node:child_process";
import { mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r66");
const OUT = path.resolve("jobs/r66-e7a-multiseed/summary.json");
const CONCURRENCY = 8;

const arms = [
  { name: "small-3y", beings: 28, ticks: 26_280, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
  { name: "thousand-1y", beings: 1_000, ticks: 8_760, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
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

  const ticked = await run(["tick", "--world-dir", dir, "--ticks", String(arm.ticks)]);
  if (ticked.code !== 0) {
    return { arm: arm.name, seed, ok: false, stage: "tick", code: ticked.code, stderr: ticked.stderr };
  }

  const info = await run(["info", "--world-dir", dir]);
  if (info.code !== 0) {
    return { arm: arm.name, seed, ok: false, stage: "info", code: info.code, stderr: info.stderr };
  }
  const parsed = JSON.parse(info.stdout);
  const births = Number(parsed.being_count) - arm.beings;
  const deaths = arm.beings + births - Number(parsed.alive_count);
  return {
    arm: arm.name,
    seed,
    ok: true,
    dir,
    ticks: Number(parsed.tick),
    alive: Number(parsed.alive_count),
    beings: Number(parsed.being_count),
    births,
    deaths,
    birth_records: Number(parsed.birth_records),
    newborns_by_sex: parsed.newborns_by_sex,
    events: Number(parsed.event_count),
    archive_records: Number(parsed.archive_records),
    archive_bytes: Number(parsed.archive_bytes),
    state_hash: parsed.state_hash,
    seconds: Number((ticked.ms / 1000).toFixed(2)),
  };
}

async function pool(items, worker) {
  const results = new Array(items.length);
  let cursor = 0;
  async function lane() {
    while (true) {
      const index = cursor++;
      if (index >= items.length) return;
      results[index] = await worker(items[index]);
      console.error(`${index + 1}/${items.length} ${items[index].arm.name} seed=${items[index].seed}`);
    }
  }
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, items.length) }, lane));
  return results;
}

const jobs = arms.flatMap((arm) => arm.seeds.map((seed) => ({ arm, seed })));
await rm(ROOT, { recursive: true, force: true });
await mkdir(ROOT, { recursive: true });

const rows = await pool(jobs, ({ arm, seed }) => one(arm, seed));

// 只对每个臂的 seed 1 做一次全量 replay，作为“独立进程重跑同 hash”的抽样证据。
const replays = [];
for (const arm of arms) {
  const dir = path.join(ROOT, `${arm.name}-seed-1`);
  const replay = await run(["replay", "--world-dir", dir, "--to", String(arm.ticks)]);
  let parsed = null;
  try {
    parsed = JSON.parse(replay.stdout);
  } catch {
    parsed = null;
  }
  replays.push({
    arm: arm.name,
    seed: 1,
    code: replay.code,
    stdout: parsed ?? replay.stdout,
    stderr: replay.stderr,
    seconds: Number((replay.ms / 1000).toFixed(2)),
  });
}

const summary = { generated_at: new Date().toISOString(), arms, rows, replays };
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok: rows.filter((row) => row.ok).length, total: rows.length, replays }, null, 2));
