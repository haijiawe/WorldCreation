#!/usr/bin/env node
// R69 证据采集：对 R66 的 16 个世界跑 `worldctl info`，只抽取只读 demography。
// 不改世界、不写快照；输出 summary.json 与 summary.md，供 verification 引用。

import { execFileSync } from "node:child_process";
import { readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");
const worldsRoot = join(root, ".tmp", "r66");
const outDir = join(root, "jobs", "r69-demography-ledger");
const worldctl = join(root, "target", "release", "worldctl.exe");

const names = readdirSync(worldsRoot, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

const worlds = [];
for (const name of names) {
  const dir = join(worldsRoot, name);
  const text = execFileSync(worldctl, ["info", "--world-dir", dir], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const info = JSON.parse(text);
  const demography = info.demography;
  if (!demography) throw new Error(`${name}: info.demography missing`);
  worlds.push({
    world: name,
    tier: name.startsWith("small-") ? "small_3y" : "thousand_1y",
    seed: Number(name.match(/seed-(\d+)$/)?.[1] ?? 0),
    alive_count: demography.alive_count,
    dead_count: demography.dead_count,
    birth_records: demography.birth_records,
    mean_age_years_x100: demography.mean_age_years_x100,
    median_age_years_x100: demography.median_age_years_x100,
    age_missing: demography.age_missing,
    unknown_death_cause: demography.unknown_death_cause,
    deaths_by_cause: demography.deaths_by_cause,
    age_bands: demography.age_bands,
  });
}

function emptyBands() {
  return Array.from({ length: 18 }, (_, index) => ({
    band: ["0-4", "5-9", "10-14", "15-19", "20-24", "25-29", "30-34", "35-39", "40-44", "45-49", "50-54", "55-59", "60-64", "65-69", "70-74", "75-79", "80-84", "85+"][index],
    alive: 0,
    dead: 0,
  }));
}

function aggregate(rows) {
  const bands = emptyBands();
  const causes = new Map();
  let alive = 0;
  let dead = 0;
  let births = 0;
  let ageMissing = 0;
  let unknownCause = 0;
  for (const row of rows) {
    alive += row.alive_count;
    dead += row.dead_count;
    births += row.birth_records;
    ageMissing += row.age_missing;
    unknownCause += row.unknown_death_cause;
    for (let index = 0; index < bands.length; index += 1) {
      bands[index].alive += row.age_bands[index].alive;
      bands[index].dead += row.age_bands[index].dead;
    }
    for (const cause of row.deaths_by_cause) {
      const key = `${cause.code}:${cause.cause}`;
      const present = causes.get(key) ?? { cause: cause.cause, code: cause.code, count: 0 };
      present.count += cause.count;
      causes.set(key, present);
    }
  }
  return {
    worlds: rows.length,
    alive_count: alive,
    dead_count: dead,
    birth_records: births,
    age_missing: ageMissing,
    unknown_death_cause: unknownCause,
    deaths_by_cause: [...causes.values()].sort((a, b) => a.code - b.code),
    age_bands: bands,
  };
}

const byTier = {};
for (const tier of [...new Set(worlds.map((row) => row.tier))].sort()) {
  byTier[tier] = aggregate(worlds.filter((row) => row.tier === tier));
}

const summary = {
  schema: 1,
  source: ".tmp/r66",
  generated_by: "jobs/r69-demography-ledger/collect.mjs",
  note: "只读 demography 快照；alive/dead 是终点状态，不是期间人年，不能直接当 CBR/CDR。",
  totals: aggregate(worlds),
  by_tier: byTier,
  worlds,
};

writeFileSync(join(outDir, "summary.json"), `${JSON.stringify(summary, null, 2)}\n`);

const formatCauses = (rows) =>
  rows.length === 0 ? "—" : rows.map((row) => `${row.cause}(${row.code})=${row.count}`).join("，");

const lines = [
  "# R69 人口年龄结构与死因读数",
  "",
  "来源：`.tmp/r66` 的 16 个世界，`worldctl info` 的 `demography` 只读对象。",
  "终点状态的 `alive/dead` 不是期间人年；本表只做死因与年龄结构分层，不重算 CBR/CDR。",
  "",
  "## 合计",
  "",
  "| 世界 | 存活 | 死亡 | 出生台账 | 年龄缺失 | 死因未知 | 死因 |",
  "|---|---:|---:|---:|---:|---:|---|",
];
for (const [label, row] of [["全部 16 个", summary.totals], ["28 人 × 3 年 × 8", byTier.small_3y], ["1000 人 × 1 年 × 8", byTier.thousand_1y]]) {
  lines.push(`| ${label} | ${row.alive_count} | ${row.dead_count} | ${row.birth_records} | ${row.age_missing} | ${row.unknown_death_cause} | ${formatCauses(row.deaths_by_cause)} |`);
}
lines.push("", "## 分年龄带", "", "| 年龄带 | 存活 | 死亡 |", "|---|---:|---:|");
for (const band of summary.totals.age_bands) {
  lines.push(`| ${band.band} | ${band.alive} | ${band.dead} |`);
}
lines.push("", "## 逐世界", "", "| 世界 | 存活 | 死亡 | 平均年龄×100 | 中位年龄×100 | 死因 |", "|---|---:|---:|---:|---:|---|");
for (const row of summary.worlds) {
  lines.push(`| ${row.world} | ${row.alive_count} | ${row.dead_count} | ${row.mean_age_years_x100} | ${row.median_age_years_x100} | ${formatCauses(row.deaths_by_cause)} |`);
}
writeFileSync(join(outDir, "summary.md"), `${lines.join("\n")}\n`);

console.log(JSON.stringify(summary.totals, null, 2));
