// R71：对每个臂的 seed 1 做一次 `replay --to 87600`。
//
// `worldctl replay` 从最近可用保存（本次为 tick 78840）重放最后一段到 87600，
// 所以它证明的是“最后 8,760 tick 与记录历史一致”，不是从创世重放 87,600 tick。
// 两个 replay 并行；结果写入 replay.json，stdout/stderr 同时落盘。判据是
// `first_divergence=null` 且 `state_hash` 等于矩阵里同世界的 hash。
import { spawn } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const SUMMARY = path.resolve("jobs/r71-e7a-10y/summary.json");
const OUT = path.resolve("jobs/r71-e7a-10y/replay.json");
const LOG = path.resolve("jobs/r71-e7a-10y/replay.txt");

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

const summary = JSON.parse(await readFile(SUMMARY, "utf8"));
const targets = summary.arms.map((arm) => {
  const row = summary.rows.find((item) => item.arm === arm.name && item.seed === 1);
  return { arm: arm.name, seed: 1, dir: row.dir, ticks: arm.ticks, expected_hash: row.state_hash };
});

const results = await Promise.all(
  targets.map(async (target) => {
    const replay = await run(["replay", "--world-dir", target.dir, "--to", String(target.ticks)]);
    let parsed = null;
    try {
      parsed = JSON.parse(replay.stdout);
    } catch {
      parsed = null;
    }
    const ok =
      replay.code === 0 &&
      parsed !== null &&
      parsed.first_divergence === null &&
      parsed.state_hash === target.expected_hash;
    return { ...target, ok, code: replay.code, stdout: parsed ?? replay.stdout, stderr: replay.stderr, seconds: Number((replay.ms / 1000).toFixed(2)) };
  }),
);

await writeFile(OUT, JSON.stringify({ generated_at: new Date().toISOString(), results }, null, 2), "utf8");
await writeFile(
  LOG,
  results.map((r) => `${r.arm} seed=${r.seed} code=${r.code} ok=${r.ok} seconds=${r.seconds}\n${r.stderr}`).join("\n"),
  "utf8",
);
console.log(JSON.stringify({ out: OUT, results }, null, 2));
