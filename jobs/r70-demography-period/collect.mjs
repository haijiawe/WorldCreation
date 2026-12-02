#!/usr/bin/env node
// R70 证据采集：对 R66 的 16 个世界跑 `worldctl info`，抽取只读 demography.period。
// 不改世界、不写快照；输出 summary.json 与 summary.md，供 verification 引用。

import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");
const worldsRoot = join(root, ".tmp", "r66");
const outDir = join(root, "jobs", "r70-demography-period");
const worldctl = join(root, "target", "release", "worldctl.exe");
const r66 = JSON.parse(readFileSync(join(root, "jobs", "r66-e7a-multiseed", "summary.json"), "utf8"));
const r66Rows = new Map(r66.rows.map((row) => [`${row.arm}:${row.seed}`, row]));

const names = readdirSync(worldsRoot, { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort();

const worlds = [];
for (const name of names) {
  const arm = name.startsWith("small-") ? "small-3y" : "thousand-1y";
  const seed = Number(name.match(/seed-(\d+)$/)?.[1] ?? 0);
  const dir = join(worldsRoot, name);
  const text = execFileSync(worldctl, ["info", "--world-dir", dir], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const info = JSON.parse(text);
  const demography = info.demography;
  if (!demography?.period) throw new Error(`${name}: info.demography.period missing`);
  const prior = r66Rows.get(`${arm}:${seed}`);
  if (!prior) throw new Error(`${name}: no R66 row`);
  worlds.push({
    world: name,
    arm,
    seed,
    offset_ticks: Number(info.tick),
    alive_count: demography.alive_count,
    dead_count: demography.dead_count,
    birth_records: demography.birth_records,
    deaths_by_cause: demography.deaths_by_cause,
    period: demography.period,
    r66_births: prior.births,
    r66_deaths: prior.deaths,
  });
}

const bandLabels = ["0-4", "5-9", "10-14", "15-19", "20-24", "25-29", "30-34", "35-39", "40-44", "45-49", "50-54", "55-59", "60-64", "65-69", "70-74", "75-79", "80-84", "85+"];

function rate(events, personYearsX100) {
  if (personYearsX100 === 0) return 0;
  return Math.floor((events * 10_000_000) / personYearsX100);
}

function aggregate(rows) {
  const bands = bandLabels.map((band) => ({
    band,
    exposure_years_x100: 0,
    deaths: 0,
    mortality_per_1000_x100: 0,
  }));
  let personYearsX100 = 0;
  let births = 0;
  let deaths = 0;
  let birthTickInferred = 0;
  let deathTickMissing = 0;
  let r66Births = 0;
  let r66Deaths = 0;
  for (const row of rows) {
    personYearsX100 += row.period.person_years_x100;
    births += row.period.births;
    deaths += row.period.deaths;
    birthTickInferred += row.period.birth_tick_inferred;
    deathTickMissing += row.period.death_tick_missing;
    r66Births += row.r66_births;
    r66Deaths += row.r66_deaths;
    for (let index = 0; index < bands.length; index += 1) {
      bands[index].exposure_years_x100 += row.period.age_bands[index].exposure_years_x100;
      bands[index].deaths += row.period.age_bands[index].deaths;
    }
  }
  for (const band of bands) {
    band.mortality_per_1000_x100 = rate(band.deaths, band.exposure_years_x100);
  }
  return {
    worlds: rows.length,
    person_years_x100: personYearsX100,
    births,
    deaths,
    cbr_per_1000_x100: rate(births, personYearsX100),
    cdr_per_1000_x100: rate(deaths, personYearsX100),
    birth_tick_inferred: birthTickInferred,
    death_tick_missing: deathTickMissing,
    r66_births: r66Births,
    r66_deaths: r66Deaths,
    age_bands: bands,
  };
}

const byTier = {};
for (const arm of [...new Set(worlds.map((row) => row.arm))].sort()) {
  byTier[arm] = aggregate(worlds.filter((row) => row.arm === arm));
}

const summary = {
  schema: 1,
  source: ".tmp/r66",
  generated_by: "jobs/r70-demography-period/collect.mjs",
  note: "person_years_x100 是从 being.born / being.died tick 累计的暴露人年，不是初始人口 × 年数；仍不升 D3。",
  totals: aggregate(worlds),
  by_tier: byTier,
  worlds,
};

writeFileSync(join(outDir, "summary.json"), `${JSON.stringify(summary, null, 2)}\n`);

const per1000 = (x100) => (x100 / 100).toFixed(2);
const years = (x100) => (x100 / 100).toFixed(2);
const lines = [
  "# R70 人口期间账本读数",
  "",
  "来源：`.tmp/r66` 的 16 个世界，`worldctl info` 的 `demography.period` 只读对象。",
  "分母是从 `being.born` / `being.died` tick 累计的暴露人年，不是 R66 的“初始人口 × 年数”。",
  "仍为终点/期间横截面，不升 D3。",
  "",
  "## 合计",
  "",
  "| 世界 | 暴露人年 | 出生 | 死亡 | CBR‰ | CDR‰ | 出生 tick 回推 | 死亡 tick 缺失 |",
  "|---|---:|---:|---:|---:|---:|---:|---:|",
];
for (const [label, row] of [
  ["全部 16 个", summary.totals],
  ["28 人 × 3 年 × 8", byTier["small-3y"]],
  ["1000 人 × 1 年 × 8", byTier["thousand-1y"]],
]) {
  lines.push(`| ${label} | ${years(row.person_years_x100)} | ${row.births} | ${row.deaths} | ${per1000(row.cbr_per_1000_x100)} | ${per1000(row.cdr_per_1000_x100)} | ${row.birth_tick_inferred} | ${row.death_tick_missing} |`);
}
lines.push(
  "",
  "## 合并年龄带",
  "",
  "| 年龄带 | 暴露人年 | 死亡 | 死亡率‰ |",
  "|---|---:|---:|---:|",
);
for (const band of summary.totals.age_bands) {
  lines.push(`| ${band.band} | ${years(band.exposure_years_x100)} | ${band.deaths} | ${per1000(band.mortality_per_1000_x100)} |`);
}
lines.push(
  "",
  "## 与 R66 粗略分母并列",
  "",
  "| 世界 | 期间出生 | R66 出生 | 期间死亡 | R66 死亡 | 暴露人年 | R66 分母人年 |",
  "|---|---:|---:|---:|---:|---:|---:|",
);
for (const row of worlds) {
  const r66Denominator = row.arm === "small-3y" ? 28 * 3 : 1000;
  lines.push(`| ${row.world} | ${row.period.births} | ${row.r66_births} | ${row.period.deaths} | ${row.r66_deaths} | ${years(row.period.person_years_x100)} | ${r66Denominator} |`);
}
writeFileSync(join(outDir, "summary.md"), `${lines.join("\n")}\n`);

console.log(JSON.stringify(summary.totals, null, 2));
