// R73：合并 16 个真实年龄别世界，并与瑞士 2024 参照对照。
//
// 合并率用合计暴露人年与合计事件重算，不对各世界率做算术平均。参照率直接复用
// R72 的 `reference-weights.json`（22 段 -> 18 段），不把不同宽度率直接平均。
// 18 带逐带报告；硬门禁用 0-4 / 5-39 / 40-64 / 65-74 / 75-84 / 85+ 六个粗带，
// 避免把 5-9 这种期望死亡不到 1 人的带当成校准失败。
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const IN = path.resolve("jobs/r73-real-age-mortality/matrix.json");
const REF = path.resolve("jobs/r72-e7a-cause-age/reference-weights.json");
const OUT_JSON = path.resolve("jobs/r73-real-age-mortality/aggregate.json");
const OUT_CMP_JSON = path.resolve("jobs/r73-real-age-mortality/swiss-comparison.json");
const OUT_MD = path.resolve("jobs/r73-real-age-mortality/summary.md");
const OUT_CMP_MD = path.resolve("jobs/r73-real-age-mortality/swiss-comparison.md");
const OUT_CSV = path.resolve("jobs/r73-real-age-mortality/age-bands.csv");
const OUT_BROAD = path.resolve("jobs/r73-real-age-mortality/broad-bands.csv");

const raw = JSON.parse(await readFile(IN, "utf8"));
const reference = JSON.parse(await readFile(REF, "utf8"));
const rows = raw.rows.filter((row) => row.ok);
const reference18 = reference.combined_bands;

if (reference18.length !== 18) throw new Error("reference weights must have 18 bands");
if (rows.length !== 16) throw new Error(`expected 16 ok worlds, got ${rows.length}`);

function rate(events, person_years_x100) {
  if (!person_years_x100) return 0;
  return Number((BigInt(events) * 10_000_000n) / BigInt(person_years_x100));
}

function emptyCause(code, cause) {
  return { code, cause, deaths: 0, age_bands: Array(18).fill(0) };
}

function summarize(selected) {
  const person_years_x100 = selected.reduce((sum, row) => sum + row.person_years_x100, 0);
  const births = selected.reduce((sum, row) => sum + row.births, 0);
  const deaths = selected.reduce((sum, row) => sum + row.deaths, 0);
  const natural_deaths = selected.reduce((sum, row) => sum + row.natural_deaths, 0);
  const unknown_death_causes = selected.reduce((sum, row) => sum + row.unknown_death_causes, 0);
  const death_age_missing = selected.reduce((sum, row) => sum + row.death_age_missing, 0);

  const bands = Array.from({ length: 18 }, (_, index) => ({
    band: selected[0].age_bands[index].band,
    exposure_years_x100: selected.reduce(
      (sum, row) => sum + row.age_bands[index].exposure_years_x100,
      0,
    ),
    deaths: selected.reduce((sum, row) => sum + row.age_bands[index].deaths, 0),
    natural_deaths: selected.reduce(
      (sum, row) => sum + row.age_bands[index].natural_deaths,
      0,
    ),
  }));
  for (const band of bands) {
    band.mortality_per_1000_x100 = rate(band.deaths, band.exposure_years_x100);
    band.natural_mortality_per_1000_x100 = rate(
      band.natural_deaths,
      band.exposure_years_x100,
    );
  }

  const causeMap = new Map();
  for (const row of selected) {
    for (const cause of row.deaths_by_cause || []) {
      if (!causeMap.has(cause.code)) causeMap.set(cause.code, emptyCause(cause.code, cause.cause));
      const target = causeMap.get(cause.code);
      target.deaths += cause.deaths;
      for (let index = 0; index < 18; index += 1) {
        target.age_bands[index] += cause.age_bands[index] || 0;
      }
    }
  }
  const deaths_by_cause = [...causeMap.values()].sort((a, b) => a.code - b.code);
  const cause_sum = deaths_by_cause.reduce((sum, cause) => sum + cause.deaths, 0);
  const natural_sum = bands.reduce((sum, band) => sum + band.natural_deaths, 0);

  return {
    worlds: selected.length,
    person_years_x100,
    person_years: Number((person_years_x100 / 100).toFixed(2)),
    births,
    deaths,
    cbr_per_1000_x100: rate(births, person_years_x100),
    cdr_per_1000_x100: rate(deaths, person_years_x100),
    natural_deaths,
    natural_cdr_per_1000_x100: rate(natural_deaths, person_years_x100),
    war_deaths: deaths_by_cause.find((cause) => cause.code === 4)?.deaths ?? 0,
    exploration_deaths: deaths_by_cause.find((cause) => cause.code === 5)?.deaths ?? 0,
    unknown_death_causes,
    death_age_missing,
    cause_reconciled: deaths === cause_sum + unknown_death_causes + death_age_missing,
    natural_reconciled: natural_deaths === natural_sum,
    age_bands: bands,
    deaths_by_cause,
  };
}

const by_arm = {};
for (const arm of ["small-10y", "thousand-10y"]) {
  by_arm[arm] = summarize(rows.filter((row) => row.arm === arm));
}
const combined = summarize(rows);

function expectedFor(band) {
  const reference_x100 = Math.round(reference18[band.index].rate_per_1000 * 100);
  return {
    reference_x100,
    expected_x100: Math.round((band.exposure_years_x100 * reference_x100) / 100_000),
  };
}

function byar95(observed) {
  if (observed === 0) return [0, 3.689];
  const lower =
    observed * (1 - 1 / (9 * observed) - 1.96 / (3 * Math.sqrt(observed))) ** 3;
  const upper =
    (observed + 1) * (1 - 1 / (9 * (observed + 1)) + 1.96 / (3 * Math.sqrt(observed + 1))) ** 3;
  return [Math.max(0, lower), upper];
}

function compare(summary) {
  let expected_x100 = 0;
  const bands = summary.age_bands.map((band, index) => {
    const expected = expectedFor({ ...band, index });
    expected_x100 += expected.expected_x100;
    return {
      band: band.band,
      exposure_years_x100: band.exposure_years_x100,
      natural_deaths: band.natural_deaths,
      natural_mortality_per_1000_x100: band.natural_mortality_per_1000_x100,
      swiss_per_1000_x100: expected.reference_x100,
      expected_deaths_x100: expected.expected_x100,
      ratio:
        band.natural_mortality_per_1000_x100 === 0
          ? 0
          : Number((band.natural_mortality_per_1000_x100 / Math.max(expected.reference_x100, 1)).toFixed(3)),
    };
  });

  const broadDefinitions = [
    { band: "0-4", from: 0, to: 0 },
    { band: "5-39", from: 1, to: 7 },
    { band: "40-64", from: 8, to: 12 },
    { band: "65-74", from: 13, to: 14 },
    { band: "75-84", from: 15, to: 16 },
    { band: "85+", from: 17, to: 17 },
  ];
  const broad = broadDefinitions.map((definition) => {
    const slice = bands.slice(definition.from, definition.to + 1);
    const observed = slice.reduce((sum, band) => sum + band.natural_deaths, 0);
    const exposure_years_x100 = slice.reduce((sum, band) => sum + band.exposure_years_x100, 0);
    const expected = slice.reduce((sum, band) => sum + band.expected_deaths_x100, 0) / 100;
    const [low, high] = byar95(observed);
    const ratio = expected === 0 ? 0 : observed / expected;
    return {
      band: definition.band,
      observed_natural_deaths: observed,
      expected_natural_deaths: Number(expected.toFixed(2)),
      natural_mortality_per_1000_x100: rate(observed, exposure_years_x100),
      ratio: Number(ratio.toFixed(3)),
      poisson_95_low: Number(low.toFixed(3)),
      poisson_95_high: Number(high.toFixed(3)),
      ratio_95_low: expected === 0 ? 0 : Number((low / expected).toFixed(3)),
      ratio_95_high: expected === 0 ? 0 : Number((high / expected).toFixed(3)),
      includes_one: expected !== 0 && low <= expected && expected <= high,
    };
  });

  const observed = summary.natural_deaths;
  const [low, high] = byar95(observed);
  return {
    observed_natural_deaths: observed,
    expected_natural_deaths_x100: expected_x100,
    expected_natural_deaths: Number((expected_x100 / 100).toFixed(2)),
    smr:
      expected_x100 === 0
        ? 0
        : Number(((observed * 100) / expected_x100).toFixed(3)),
    smr_95_low: expected_x100 === 0 ? 0 : Number(((low * 100) / expected_x100).toFixed(3)),
    smr_95_high: expected_x100 === 0 ? 0 : Number(((high * 100) / expected_x100).toFixed(3)),
    broad_bands: broad,
    bands,
  };
}

const comparison = {
  generated_at: raw.generated_at,
  reference: {
    source: "Switzerland 2024, permanent resident population",
    age_specific_source:
      "UN World Population Prospects 2024 (medium variant), Switzerland 2024, via PopulationPyramid.net",
    crude_birth_rate_per_1000: 8.7,
    crude_death_rate_per_1000: 7.93,
    life_expectancy_at_birth_years: 84.2,
    note: "瑞士 CDR 是全因、含外部因素但不含战争；本视图 natural 只排除 War/Exploration。",
  },
  by_arm: {
    "small-10y": compare(by_arm["small-10y"]),
    "thousand-10y": compare(by_arm["thousand-10y"]),
  },
  combined: compare(combined),
};

await writeFile(
  OUT_JSON,
  JSON.stringify({ generated_at: raw.generated_at, ok: raw.ok, total: raw.total, by_arm, combined }, null, 2),
  "utf8",
);
await writeFile(OUT_CMP_JSON, JSON.stringify(comparison, null, 2), "utf8");

const fmt = (x100) => (x100 / 100).toFixed(2);
const csv = ["band,exposure_years,natural_deaths,natural_mortality_per_1000,swiss_per_1000,expected_deaths,ratio"];
for (const band of comparison.combined.bands) {
  csv.push(
    [
      band.band,
      fmt(band.exposure_years_x100),
      band.natural_deaths,
      fmt(band.natural_mortality_per_1000_x100),
      fmt(band.swiss_per_1000_x100),
      (band.expected_deaths_x100 / 100).toFixed(2),
      band.ratio,
    ].join(","),
  );
}
await writeFile(OUT_CSV, csv.join("\n") + "\n", "utf8");

const broadCsv = [
  "band,observed_natural_deaths,expected_natural_deaths,natural_mortality_per_1000,ratio,ratio_95_low,ratio_95_high,includes_one",
];
for (const band of comparison.combined.broad_bands) {
  broadCsv.push(
    [
      band.band,
      band.observed_natural_deaths,
      band.expected_natural_deaths,
      fmt(band.natural_mortality_per_1000_x100),
      band.ratio,
      band.ratio_95_low,
      band.ratio_95_high,
      band.includes_one,
    ].join(","),
  );
}
await writeFile(OUT_BROAD, broadCsv.join("\n") + "\n", "utf8");

const md = [];
md.push("# R73 默认真实年龄别死亡：三年多 seed 矩阵");
md.push("");
md.push(`生成时间：${raw.generated_at}；世界：${raw.ok}/${raw.total} ok；模型：${raw.model}。`);
md.push("");
md.push("## 1. 合并读数");
md.push("");
md.push("| 臂 | 世界 | 暴露人年 | 出生 | 全因死亡 | CBR | 全因 CDR | 自然死亡 | 自然 CDR | War | Disease | Fate | 未知原因 | 缺年龄 |");
md.push("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
const causeCount = (arm, code) => arm.deaths_by_cause.find((cause) => cause.code === code)?.deaths ?? 0;
for (const [name, arm] of Object.entries(by_arm)) {
  md.push(`| ${name} | ${arm.worlds} | ${fmt(arm.person_years_x100)} | ${arm.births} | ${arm.deaths} | ${fmt(arm.cbr_per_1000_x100)}‰ | ${fmt(arm.cdr_per_1000_x100)}‰ | ${arm.natural_deaths} | ${fmt(arm.natural_cdr_per_1000_x100)}‰ | ${arm.war_deaths} | ${causeCount(arm, 6)} | ${causeCount(arm, 7)} | ${arm.unknown_death_causes} | ${arm.death_age_missing} |`);
}
md.push(`| 合计 | ${combined.worlds} | ${fmt(combined.person_years_x100)} | ${combined.births} | ${combined.deaths} | ${fmt(combined.cbr_per_1000_x100)}‰ | ${fmt(combined.cdr_per_1000_x100)}‰ | ${combined.natural_deaths} | ${fmt(combined.natural_cdr_per_1000_x100)}‰ | ${combined.war_deaths} | ${causeCount(combined, 6)} | ${causeCount(combined, 7)} | ${combined.unknown_death_causes} | ${combined.death_age_missing} |`);
md.push("");
md.push("## 2. 粗带对照（硬门禁）");
md.push("");
md.push("| 粗带 | 实测自然死亡 | 期望 | 自然死亡率 | 比值 | 95% Poisson 区间 | 含 1？ |");
md.push("|---|---:|---:|---:|---:|---:|---:|");
for (const band of comparison.combined.broad_bands) {
  md.push(`| ${band.band} | ${band.observed_natural_deaths} | ${band.expected_natural_deaths} | ${fmt(band.natural_mortality_per_1000_x100)}‰ | ${band.ratio} | ${band.ratio_95_low}–${band.ratio_95_high} | ${band.includes_one ? "是" : "否"} |`);
}
md.push("");
md.push(`合计 SMR **${comparison.combined.smr}**（95% 区间 ${comparison.combined.smr_95_low}–${comparison.combined.smr_95_high}），期望 **${comparison.combined.expected_natural_deaths}**、实测 **${comparison.combined.observed_natural_deaths}**。`);
md.push("");
md.push("## 3. 18 个年龄带（自然口径）");
md.push("");
md.push("| 年龄带 | 暴露人年 | 自然死亡 | 自然死亡率 | 瑞士参照 | 比值 | 期望死亡 |");
md.push("|---|---:|---:|---:|---:|---:|---:|");
for (const band of comparison.combined.bands) {
  md.push(`| ${band.band} | ${fmt(band.exposure_years_x100)} | ${band.natural_deaths} | ${fmt(band.natural_mortality_per_1000_x100)}‰ | ${fmt(band.swiss_per_1000_x100)}‰ | ${band.ratio} | ${(band.expected_deaths_x100 / 100).toFixed(2)} |`);
}
md.push("");
md.push("## 4. 对账");
md.push("");
md.push(`- 全因死亡 = 死因合计 + 未知原因 + 缺年龄：${combined.cause_reconciled ? "pass" : "FAIL"}。`);
md.push(`- 自然死亡 = 18 带自然死亡合计：${combined.natural_reconciled ? "pass" : "FAIL"}。`);
md.push("- 逐世界原始读数见 `matrix.json`；18 带表见 `age-bands.csv`，粗带表见 `broad-bands.csv`。");
md.push("");
await writeFile(OUT_MD, md.join("\n"), "utf8");

const cm = [];
cm.push("# R73 与瑞士 2024 的年龄别对照");
cm.push("");
cm.push(`参照：${comparison.reference.source}；年龄别率：${comparison.reference.age_specific_source}。`);
cm.push("");
cm.push("## 1. 总率");
cm.push("");
cm.push("| 指标 | 本世界 | 瑞士 2024 | 差 |");
cm.push("|---|---:|---:|---:|");
cm.push(`| CBR | ${fmt(combined.cbr_per_1000_x100)}‰ | ${comparison.reference.crude_birth_rate_per_1000}‰ | ${((combined.cbr_per_1000_x100 / 100) - comparison.reference.crude_birth_rate_per_1000).toFixed(2)}‰ |`);
cm.push(`| 全因 CDR | ${fmt(combined.cdr_per_1000_x100)}‰ | ${comparison.reference.crude_death_rate_per_1000}‰ | ${((combined.cdr_per_1000_x100 / 100) - comparison.reference.crude_death_rate_per_1000).toFixed(2)}‰ |`);
cm.push(`| 自然 CDR | ${fmt(combined.natural_cdr_per_1000_x100)}‰ | ${comparison.reference.crude_death_rate_per_1000}‰ | ${((combined.natural_cdr_per_1000_x100 / 100) - comparison.reference.crude_death_rate_per_1000).toFixed(2)}‰ |`);
cm.push("");
cm.push("## 2. 直接标准化");
cm.push("");
cm.push(`把瑞士 18 段年龄别率乘在本世界暴露人年上，期望自然死亡 **${comparison.combined.expected_natural_deaths}** 人；实测 **${comparison.combined.observed_natural_deaths}** 人；SMR **${comparison.combined.smr}**（95% ${comparison.combined.smr_95_low}–${comparison.combined.smr_95_high}）。`);
cm.push("");
cm.push("| 粗带 | 实测 | 期望 | 比值 | 95% 区间 | 含 1？ |");
cm.push("|---|---:|---:|---:|---:|---:|");
for (const band of comparison.combined.broad_bands) {
  cm.push(`| ${band.band} | ${band.observed_natural_deaths} | ${band.expected_natural_deaths} | ${band.ratio} | ${band.ratio_95_low}–${band.ratio_95_high} | ${band.includes_one ? "是" : "否"} |`);
}
cm.push("");
cm.push("## 3. 口径");
cm.push("");
cm.push("- 瑞士 CDR 7.93‰ 是全因、含外部因素但不含战争；本世界“自然”只排除 War 与 Exploration。");
cm.push("- 5–39 岁的期望死亡很少，单个 5 岁带不足以判失败；硬门禁只看 5–39 合计。");
cm.push("- 本世界年龄结构不是瑞士年龄结构；SMR 是直接标准化，不是“世界人口等于瑞士人口”的断言。");
cm.push("");
await writeFile(OUT_CMP_MD, cm.join("\n"), "utf8");

console.log(
  JSON.stringify(
    {
      aggregate: OUT_JSON,
      comparison: OUT_CMP_JSON,
      summary: OUT_MD,
      combined: {
        person_years: combined.person_years,
        births: combined.births,
        deaths: combined.deaths,
        natural_deaths: combined.natural_deaths,
        cbr: combined.cbr_per_1000_x100,
        cdr: combined.cdr_per_1000_x100,
        natural_cdr: combined.natural_cdr_per_1000_x100,
        smr: comparison.combined.smr,
        expected_natural: comparison.combined.expected_natural_deaths,
        broad: comparison.combined.broad_bands,
      },
    },
    null,
    2,
  ),
);
