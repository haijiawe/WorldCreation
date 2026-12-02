// R74：用 22 段投影只读重采 R73 的 16 个已跑世界。
//
// 不新建、不推进、不保存世界；只调用 release `worldctl info`，把
// `demography.period` 的 22 带暴露/死亡/自然死亡与死因交叉原样收下来。
// 这样 E7a 的细带证据与 R73 的世界状态完全同一批，不会因为重跑引入新随机。
//
// 用法（仓库根目录）：
//   node jobs/r74-fine-age-bands/collect-fine.mjs
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r73");
const OUT = path.resolve("jobs/r74-fine-age-bands/fine-matrix.json");
const LABELS = [
  "0",
  "1-4",
  "5-9",
  "10-14",
  "15-19",
  "20-24",
  "25-29",
  "30-34",
  "35-39",
  "40-44",
  "45-49",
  "50-54",
  "55-59",
  "60-64",
  "65-69",
  "70-74",
  "75-79",
  "80-84",
  "85-89",
  "90-94",
  "95-99",
  "100+",
];

const arms = [
  { name: "small-10y", beings: 28, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
  { name: "thousand-10y", beings: 1_000, seeds: [1, 2, 3, 4, 5, 6, 7, 8] },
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

async function one(arm, seed) {
  const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
  const info = await readInfo(dir);
  if (info.error) return { arm: arm.name, seed, ok: false, stage: "info", error: info.error };
  const parsed = info.parsed;
  const period = parsed.demography?.period;
  if (!period) return { arm: arm.name, seed, ok: false, stage: "period", error: "demography.period missing" };
  const bands = period.age_bands;
  if (!Array.isArray(bands) || bands.length !== LABELS.length) {
    return {
      arm: arm.name,
      seed,
      ok: false,
      stage: "bands",
      error: `expected ${LABELS.length} bands, got ${Array.isArray(bands) ? bands.length : "not-array"}`,
    };
  }
  const labels_ok = bands.every((band, index) => band.band === LABELS[index]);
  const exposure_sum = bands.reduce((sum, band) => sum + Number(band.exposure_years_x100 || 0), 0);
  const person_years_x100 = Number(period.person_years_x100 || 0);
  const exposure_gap = person_years_x100 - exposure_sum;
  const natural_sum = bands.reduce((sum, band) => sum + Number(band.natural_deaths || 0), 0);
  const deaths_sum = bands.reduce((sum, band) => sum + Number(band.deaths || 0), 0);
  const clean =
    Number(period.birth_tick_inferred) === 0 &&
    Number(period.death_tick_missing) === 0 &&
    Number(period.unknown_death_causes) === 0 &&
    Number(period.death_age_missing) === 0;
  return {
    arm: arm.name,
    seed,
    ok: labels_ok && clean && exposure_gap >= 0 && exposure_gap <= LABELS.length,
    stage: "done",
    dir,
    ticks: Number(parsed.tick),
    starting_beings: arm.beings,
    alive: Number(parsed.alive_count),
    beings: Number(parsed.being_count),
    births: Number(period.births),
    deaths: Number(period.deaths),
    natural_deaths: Number(period.natural_deaths),
    person_years_x100,
    cbr_per_1000_x100: Number(period.cbr_per_1000_x100),
    cdr_per_1000_x100: Number(period.cdr_per_1000_x100),
    natural_cdr_per_1000_x100: Number(period.natural_cdr_per_1000_x100),
    birth_tick_inferred: Number(period.birth_tick_inferred),
    death_tick_missing: Number(period.death_tick_missing),
    unknown_death_causes: Number(period.unknown_death_causes),
    death_age_missing: Number(period.death_age_missing),
    state_hash: parsed.state_hash,
    labels_ok,
    exposure_gap,
    natural_sum,
    deaths_sum,
    reconciled: natural_sum === Number(period.natural_deaths) && deaths_sum === Number(period.deaths),
    period,
    seconds: Number((info.ms / 1000).toFixed(2)),
  };
}

const rows = [];
for (const arm of arms) {
  for (const seed of arm.seeds) {
    const row = await one(arm, seed);
    rows.push(row);
    console.error(`${row.ok ? "ok" : "FAIL"} ${arm.name} seed=${seed} ${JSON.stringify(row.error || "")}`);
  }
}

const summary = {
  generated_at: new Date().toISOString(),
  worldctl: WORLDCTL,
  source_root: ROOT,
  labels: LABELS,
  rows,
  ok: rows.filter((row) => row.ok).length,
  total: rows.length,
};
await mkdir(path.dirname(OUT), { recursive: true });
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok: summary.ok, total: summary.total }, null, 2));
