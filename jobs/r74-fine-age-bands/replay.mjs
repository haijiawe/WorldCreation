// R74：对两臂 seed 1 做一次 `worldctl replay --to 26280`。
//
// 投影改成 22 带不应影响世界状态；本脚本用 fine-matrix.json 里记录的 hash 作期望，
// 证明“最后 8,760 tick 重放一致”，不是从创世重放 26,280 tick。
// 两个 replay 并行；结果写 replay.json，stdout/stderr 落 replay.txt。
import { spawn } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const MATRIX = path.resolve("jobs/r74-fine-age-bands/fine-matrix.json");
const OUT = path.resolve("jobs/r74-fine-age-bands/replay.json");
const LOG = path.resolve("jobs/r74-fine-age-bands/replay.txt");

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

const matrix = JSON.parse(await readFile(MATRIX, "utf8"));
const targets = ["small-10y", "thousand-10y"].map((arm) => {
  const row = matrix.rows.find((item) => item.arm === arm && item.seed === 1);
  if (!row) throw new Error(`missing ${arm} seed 1`);
  return { arm, seed: 1, dir: row.dir, ticks: 26_280, expected_hash: row.state_hash };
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
    return {
      ...target,
      ok,
      code: replay.code,
      stdout: parsed ?? replay.stdout,
      stderr: replay.stderr,
      seconds: Number((replay.ms / 1000).toFixed(2)),
    };
  }),
);

await writeFile(OUT, JSON.stringify({ generated_at: new Date().toISOString(), results }, null, 2), "utf8");
await writeFile(
  LOG,
  results
    .map(
      (r) =>
        `${r.arm} seed=${r.seed} code=${r.code} ok=${r.ok} seconds=${r.seconds} divergence=${r.stdout?.first_divergence} hash=${r.stdout?.state_hash}\n${r.stderr}`,
    )
    .join("\n"),
  "utf8",
);
console.log(JSON.stringify({ out: OUT, results }, null, 2));
