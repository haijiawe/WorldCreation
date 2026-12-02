// R71：把 16 个十年世界的 `demography.period` 汇总成可读表格。
//
// 只读 summary.json；合并率用合计暴露人年与合计事件重算，不对各世界率做算术平均。
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const IN = path.resolve("jobs/r71-e7a-10y/summary.json");
const OUT_JSON = path.resolve("jobs/r71-e7a-10y/aggregate.json");
const OUT_MD = path.resolve("jobs/r71-e7a-10y/summary.md");

const raw = JSON.parse(await readFile(IN, "utf8"));
const rows = raw.rows;

function rate(events, person_years_x100) {
  if (!person_years_x100) return 0;
  return Number((BigInt(events) * 10_000_000n) / BigInt(person_years_x100));
}

function summarize(rows) {
  const person_years_x100 = rows.reduce((sum, row) => sum + row.person_years_x100, 0);
  const births = rows.reduce((sum, row) => sum + row.births, 0);
  const deaths = rows.reduce((sum, row) => sum + row.deaths, 0);
  const bands = Array.from({ length: 18 }, (_, index) => ({
    band: rows[0].age_bands[index].band,
    exposure_years_x100: rows.reduce((sum, row) => sum + row.age_bands[index].exposure_years_x100, 0),
    deaths: rows.reduce((sum, row) => sum + row.age_bands[index].deaths, 0),
  }));
  for (const band of bands) {
    band.mortality_per_1000_x100 = rate(band.deaths, band.exposure_years_x100);
  }
  return {
    worlds: rows.length,
    person_years_x100,
    person_years: Number((person_years_x100 / 100).toFixed(2)),
    births,
    deaths,
    cbr_per_1000_x100: rate(births, person_years_x100),
    cdr_per_1000_x100: rate(deaths, person_years_x100),
    age_bands: bands,
  };
}

const by_arm = {};
for (const arm of raw.arms) {
  by_arm[arm.name] = summarize(rows.filter((row) => row.arm === arm.name && row.ok));
}

const aggregate = {
  generated_at: raw.generated_at,
  ok: raw.ok,
  total: raw.total,
  by_arm,
  combined: summarize(rows.filter((row) => row.ok)),
};

await writeFile(OUT_JSON, JSON.stringify(aggregate, null, 2), "utf8");

const fmt = (x100) => (x100 / 100).toFixed(2);
const pct = (x100) => (x100 / 100).toFixed(2);
const md = [];
md.push("# R71 E7a 十年多 seed 矩阵");
md.push("");
md.push(`生成时间：${raw.generated_at}；世界：${raw.ok}/${raw.total} ok。`);
md.push("");
md.push("## 1. 合并读数");
md.push("");
md.push("| 臂 | 世界 | 暴露人年 | 出生 | 死亡 | CBR | CDR |");
md.push("|---|---:|---:|---:|---:|---:|---:|");
for (const [name, arm] of Object.entries(by_arm)) {
  md.push(`| ${name} | ${arm.worlds} | ${fmt(arm.person_years_x100)} | ${arm.births} | ${arm.deaths} | ${pct(arm.cbr_per_1000_x100)}‰ | ${pct(arm.cdr_per_1000_x100)}‰ |`);
}
const all = aggregate.combined;
md.push(`| 合计 | ${all.worlds} | ${fmt(all.person_years_x100)} | ${all.births} | ${all.deaths} | ${pct(all.cbr_per_1000_x100)}‰ | ${pct(all.cdr_per_1000_x100)}‰ |`);
md.push("");
md.push("## 2. 逐世界");
md.push("");
md.push("| 臂 | seed | tick | alive | beings | 出生 | 死亡 | 暴露人年 | CBR | CDR | hash 前 8 |");
md.push("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|");
for (const row of rows) {
  if (!row.ok) {
    md.push(`| ${row.arm} | ${row.seed} | — | — | — | — | — | — | — | — | 失败：${row.stage} |`);
    continue;
  }
  md.push(`| ${row.arm} | ${row.seed} | ${row.ticks} | ${row.alive} | ${row.beings} | ${row.births} | ${row.deaths} | ${fmt(row.person_years_x100)} | ${pct(row.cbr_per_1000_x100)}‰ | ${pct(row.cdr_per_1000_x100)}‰ | ${row.state_hash.slice(0, 8)} |`);
}
md.push("");
md.push("## 3. 合并年龄带");
md.push("");
md.push("| 年龄带 | 暴露人年 | 死亡 | 死亡率 |");
md.push("|---|---:|---:|---:|");
for (const band of all.age_bands) {
  md.push(`| ${band.band} | ${fmt(band.exposure_years_x100)} | ${band.deaths} | ${pct(band.mortality_per_1000_x100)}‰ |`);
}
md.push("");
md.push("## 4. 口径检查");
md.push("");
const reconciled = rows.filter((row) => row.ok && row.reconciled).length;
const clean = rows.filter((row) => row.ok && row.period_clean).length;
md.push(`- 期间出生/死亡与 being 计数对账：${reconciled}/${raw.ok}。`);
md.push(`- \`birth_tick_inferred=0\` 且 \`death_tick_missing=0\`：${clean}/${raw.ok}。`);
md.push(`- 合并 CBR/CDR 用合计 \`person_years_x100\` 与合计事件重算，不做率平均。`);
md.push("");
await writeFile(OUT_MD, md.join("\n"), "utf8");
console.log(JSON.stringify({ out: OUT_MD, aggregate }, null, 2));
