// R72：把 16 个世界的死因 × 年龄交叉账本合并，并与瑞士 2024 参照对照。
//
// 合并率用合计暴露人年与合计事件重算，不对各世界率做算术平均。瑞士 22 段合并到视图
// 18 段时，0-4 与 85+ 的组内权重显式写在 reference-weights.json，不把不同宽度的率直接平均。
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const IN = path.resolve("jobs/r72-e7a-cause-age/cross.json");
const REF = path.resolve("crates/world-sim/tests/data/demography_switzerland_2024.json");
const OUT_JSON = path.resolve("jobs/r72-e7a-cause-age/aggregate.json");
const OUT_MD = path.resolve("jobs/r72-e7a-cause-age/summary.md");
const OUT_CSV = path.resolve("jobs/r72-e7a-cause-age/cause-age.csv");
const OUT_CMP_JSON = path.resolve("jobs/r72-e7a-cause-age/swiss-comparison.json");
const OUT_CMP_MD = path.resolve("jobs/r72-e7a-cause-age/swiss-comparison.md");
const OUT_WEIGHTS = path.resolve("jobs/r72-e7a-cause-age/reference-weights.json");

const raw = JSON.parse(await readFile(IN, "utf8"));
const swiss = JSON.parse(await readFile(REF, "utf8"));
const rows = raw.rows;

function rate(events, person_years_x100) {
  if (!person_years_x100) return 0;
  return Number((BigInt(events) * 10_000_000n) / BigInt(person_years_x100));
}

function emptyCause(code, cause) {
  return { code, cause, deaths: 0, age_bands: Array(18).fill(0) };
}

function summarize(rows) {
  const person_years_x100 = rows.reduce((sum, row) => sum + row.period.person_years_x100, 0);
  const births = rows.reduce((sum, row) => sum + row.period.births, 0);
  const deaths = rows.reduce((sum, row) => sum + row.period.deaths, 0);
  const natural_deaths = rows.reduce((sum, row) => sum + row.period.natural_deaths, 0);
  const unknown_death_causes = rows.reduce(
    (sum, row) => sum + row.period.unknown_death_causes,
    0,
  );
  const death_age_missing = rows.reduce((sum, row) => sum + row.period.death_age_missing, 0);

  const bands = Array.from({ length: 18 }, (_, index) => ({
    band: rows[0].period.age_bands[index].band,
    exposure_years_x100: rows.reduce(
      (sum, row) => sum + row.period.age_bands[index].exposure_years_x100,
      0,
    ),
    deaths: rows.reduce((sum, row) => sum + row.period.age_bands[index].deaths, 0),
    natural_deaths: rows.reduce(
      (sum, row) => sum + row.period.age_bands[index].natural_deaths,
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
  for (const row of rows) {
    for (const cause of row.period.deaths_by_cause) {
      if (!causeMap.has(cause.code)) {
        causeMap.set(cause.code, emptyCause(cause.code, cause.cause));
      }
      const target = causeMap.get(cause.code);
      target.deaths += cause.deaths;
      for (let index = 0; index < 18; index += 1) {
        target.age_bands[index] += cause.age_bands[index];
      }
    }
  }
  const deaths_by_cause = [...causeMap.values()].sort((a, b) => a.code - b.code);

  const cause_sum = deaths_by_cause.reduce((sum, cause) => sum + cause.deaths, 0);
  const natural_sum = bands.reduce((sum, band) => sum + band.natural_deaths, 0);
  return {
    worlds: rows.length,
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
  by_arm[arm] = summarize(rows.filter((row) => row.ok && row.arm === arm));
}
const combined = summarize(rows.filter((row) => row.ok));

// 瑞士 22 段 / 男女两列 -> 视图 18 段。权重只用于把 0 与 1-4、85-89…100+ 合成一个
// 宽段；它们来自 2024 年人口金字塔的近似占比，不进入世界状态。
const zeroToFourWeights = { "0": 0.20, "1-4": 0.80 };
const eightyFivePlusWeights = {
  "85-89": 0.63,
  "90-94": 0.29,
  "95-99": 0.075,
  "100+": 0.005,
};
const refBands = swiss.age_specific_death_rates.age_bands;
const refFemale = swiss.age_specific_death_rates.female;
const refMale = swiss.age_specific_death_rates.male;
const refCombined = refFemale.map((value, index) => (value + refMale[index]) / 2);

function weighted(weights) {
  return Object.entries(weights).reduce((sum, [band, weight]) => {
    const index = refBands.indexOf(band);
    if (index < 0) throw new Error(`missing Swiss band ${band}`);
    return sum + refCombined[index] * weight;
  }, 0);
}

const reference18 = [
  {
    band: "0-4",
    rate_per_1000: weighted(zeroToFourWeights),
    note: "0 与 1-4 按 0.20/0.80 合并；权重是 2024 金字塔的近似人口占比",
  },
  ...refBands.slice(2, 18).map((band, offset) => ({
    band,
    rate_per_1000: refCombined[offset + 2],
    note: "与瑞士同宽段",
  })),
  {
    band: "85+",
    rate_per_1000: weighted(eightyFivePlusWeights),
    note: "85-89/90-94/95-99/100+ 按 0.63/0.29/0.075/0.005 合并；近似权重",
  },
];

await writeFile(
  OUT_WEIGHTS,
  JSON.stringify(
    {
      source: swiss.age_specific_death_rates.source,
      url: swiss.age_specific_death_rates.url,
      note: "只用于把瑞士 22 段合并到视图 18 段；权重是 2024 人口金字塔的近似占比，不进入世界状态。",
      zero_to_four: zeroToFourWeights,
      eighty_five_plus: eightyFivePlusWeights,
      combined_bands: reference18,
    },
    null,
    2,
  ),
  "utf8",
);

function compare(arm) {
  const observed = arm.natural_deaths;
  let expected_x100 = 0;
  const bands = arm.age_bands.map((band, index) => {
    const reference = reference18[index];
    const reference_x100 = Math.round(reference.rate_per_1000 * 100);
    const expected_band_x100 = Math.round(
      (band.exposure_years_x100 * reference_x100) / 100_000,
    );
    expected_x100 += expected_band_x100;
    return {
      band: band.band,
      exposure_years_x100: band.exposure_years_x100,
      natural_deaths: band.natural_deaths,
      natural_mortality_per_1000_x100: band.natural_mortality_per_1000_x100,
      swiss_per_1000_x100: reference_x100,
      expected_deaths_x100: expected_band_x100,
      ratio:
        band.natural_mortality_per_1000_x100 === 0
          ? 0
          : Number(
              (
                band.natural_mortality_per_1000_x100 /
                Math.max(reference_x100, 1)
              ).toFixed(3),
            ),
    };
  });
  return {
    observed_natural_deaths: observed,
    expected_natural_deaths_x100: expected_x100,
    expected_natural_deaths: Number((expected_x100 / 100).toFixed(2)),
    smr:
      expected_x100 === 0
        ? 0
        : Number(((observed * 100) / expected_x100).toFixed(3)),
    bands,
  };
}

const comparison = {
  generated_at: raw.generated_at,
  reference: {
    source: swiss.reference,
    age_specific_source: swiss.age_specific_death_rates.source,
    url: swiss.age_specific_death_rates.url,
    crude_birth_rate_per_1000: swiss.crude_birth_rate_per_1000,
    crude_death_rate_per_1000: swiss.crude_death_rate_per_1000,
    life_expectancy_at_birth_years: swiss.life_expectancy_at_birth_years,
    note: "瑞士 CDR 是全因、含外部原因但不含战争；本视图 natural 只排除 War/Exploration。",
  },
  by_arm: {
    "small-10y": compare(by_arm["small-10y"]),
    "thousand-10y": compare(by_arm["thousand-10y"]),
  },
  combined: compare(combined),
};

const aggregate = {
  generated_at: raw.generated_at,
  ok: raw.ok,
  total: raw.total,
  by_arm,
  combined,
};
await writeFile(OUT_JSON, JSON.stringify(aggregate, null, 2), "utf8");
await writeFile(OUT_CMP_JSON, JSON.stringify(comparison, null, 2), "utf8");

const fmt = (x100) => (x100 / 100).toFixed(2);
const pct = (x100) => (x100 / 100).toFixed(2);

const csv = ["cause,code," + combined.age_bands.map((band) => band.band).join(",")];
for (const cause of combined.deaths_by_cause) {
  csv.push([cause.cause, cause.code, ...cause.age_bands].join(","));
}
await writeFile(OUT_CSV, csv.join("\n") + "\n", "utf8");

const md = [];
md.push("# R72 E7a 死因 × 年龄交叉账本");
md.push("");
md.push(`生成时间：${raw.generated_at}；世界：${raw.ok}/${raw.total} ok。`);
md.push("");
md.push("## 1. 合并读数");
md.push("");
md.push("| 臂 | 世界 | 暴露人年 | 出生 | 全因死亡 | CBR | 全因 CDR | 自然死亡 | 自然 CDR | War | 未知原因 | 缺年龄 |");
md.push("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
for (const [name, arm] of Object.entries(by_arm)) {
  md.push(`| ${name} | ${arm.worlds} | ${fmt(arm.person_years_x100)} | ${arm.births} | ${arm.deaths} | ${pct(arm.cbr_per_1000_x100)}‰ | ${pct(arm.cdr_per_1000_x100)}‰ | ${arm.natural_deaths} | ${pct(arm.natural_cdr_per_1000_x100)}‰ | ${arm.war_deaths} | ${arm.unknown_death_causes} | ${arm.death_age_missing} |`);
}
md.push(`| 合计 | ${combined.worlds} | ${fmt(combined.person_years_x100)} | ${combined.births} | ${combined.deaths} | ${pct(combined.cbr_per_1000_x100)}‰ | ${pct(combined.cdr_per_1000_x100)}‰ | ${combined.natural_deaths} | ${pct(combined.natural_cdr_per_1000_x100)}‰ | ${combined.war_deaths} | ${combined.unknown_death_causes} | ${combined.death_age_missing} |`);
md.push("");
md.push("## 2. 18 个年龄带（全因与自然口径）");
md.push("");
md.push("| 年龄带 | 暴露人年 | 全因死亡 | 全因死亡率 | 自然死亡 | 自然死亡率 |");
md.push("|---|---:|---:|---:|---:|---:|");
for (const band of combined.age_bands) {
  md.push(`| ${band.band} | ${fmt(band.exposure_years_x100)} | ${band.deaths} | ${pct(band.mortality_per_1000_x100)}‰ | ${band.natural_deaths} | ${pct(band.natural_mortality_per_1000_x100)}‰ |`);
}
md.push("");
md.push("## 3. 死因合计");
md.push("");
md.push("| 原因 | 码 | 死亡 |");
md.push("|---|---:|---:|");
for (const cause of combined.deaths_by_cause) {
  md.push(`| ${cause.cause} | ${cause.code} | ${cause.deaths} |`);
}
md.push(`| 未知原因 | — | ${combined.unknown_death_causes} |`);
md.push(`| 有原因但缺年龄 | — | ${combined.death_age_missing} |`);
md.push("");
md.push("## 4. 对账");
md.push("");
md.push(`- 全因死亡 = 死因合计 + 未知原因 + 缺年龄：${combined.cause_reconciled ? "pass" : "FAIL"}。`);
md.push(`- 自然死亡 = 18 带自然死亡合计：${combined.natural_reconciled ? "pass" : "FAIL"}。`);
md.push("- 交叉矩阵逐格见 `cause-age.csv`；逐世界原始读数见 `cross.json`。");
md.push("");
await writeFile(OUT_MD, md.join("\n"), "utf8");

const cmp = comparison.combined;
const cm = [];
cm.push("# R72 与瑞士 2024 的现实对照");
cm.push("");
cm.push(`参照：${comparison.reference.source}；年龄别率：${comparison.reference.age_specific_source}。`);
cm.push("");
cm.push("## 1. 合并率");
cm.push("");
cm.push("| 指标 | 本世界 | 瑞士 2024 | 差 |");
cm.push("|---|---:|---:|---:|");
cm.push(`| CBR | ${pct(combined.cbr_per_1000_x100)}‰ | ${comparison.reference.crude_birth_rate_per_1000}‰ | ${((combined.cbr_per_1000_x100 / 100) - comparison.reference.crude_birth_rate_per_1000).toFixed(2)}‰ |`);
cm.push(`| 全因 CDR | ${pct(combined.cdr_per_1000_x100)}‰ | ${comparison.reference.crude_death_rate_per_1000}‰ | ${((combined.cdr_per_1000_x100 / 100) - comparison.reference.crude_death_rate_per_1000).toFixed(2)}‰ |`);
cm.push(`| 自然 CDR | ${pct(combined.natural_cdr_per_1000_x100)}‰ | ${comparison.reference.crude_death_rate_per_1000}‰ | ${((combined.natural_cdr_per_1000_x100 / 100) - comparison.reference.crude_death_rate_per_1000).toFixed(2)}‰ |`);
cm.push("");
cm.push("## 2. 年龄别自然死亡率与直接标准化");
cm.push("");
cm.push(`把瑞士 18 段年龄别率乘在本世界暴露人年上，期望自然死亡 **${cmp.expected_natural_deaths}** 人；实测 **${cmp.observed_natural_deaths}** 人；SMR **${cmp.smr}**。`);
cm.push("");
cm.push("| 年龄带 | 本世界自然死亡率 | 瑞士参照 | 比值 | 期望死亡 |");
cm.push("|---|---:|---:|---:|---:|");
for (const band of cmp.bands) {
  cm.push(`| ${band.band} | ${pct(band.natural_mortality_per_1000_x100)}‰ | ${pct(band.swiss_per_1000_x100)}‰ | ${band.ratio} | ${(band.expected_deaths_x100 / 100).toFixed(2)} |`);
}
cm.push("");
cm.push("## 3. 口径");
cm.push("");
cm.push("- 瑞士 CDR 7.93‰ 是全因、含外部原因但不含战争；本世界“自然”只排除 War 与 Exploration。");
cm.push("- 0-4 与 85+ 的瑞士组内权重是 2024 人口金字塔的近似占比，见 `reference-weights.json`；它们只用于对照，不进入世界状态。");
cm.push("- 本世界年龄结构不是瑞士年龄结构；SMR 是直接标准化，不是“世界人口等于瑞士人口”的断言。");
cm.push("");
await writeFile(OUT_CMP_MD, cm.join("\n"), "utf8");

console.log(
  JSON.stringify(
    {
      aggregate: OUT_JSON,
      comparison: OUT_CMP_JSON,
      summary: OUT_MD,
      csv: OUT_CSV,
      combined: {
        person_years: combined.person_years,
        births: combined.births,
        deaths: combined.deaths,
        natural_deaths: combined.natural_deaths,
        cbr: combined.cbr_per_1000_x100,
        cdr: combined.cdr_per_1000_x100,
        natural_cdr: combined.natural_cdr_per_1000_x100,
        smr: cmp.smr,
        expected_natural: cmp.expected_natural_deaths,
      },
    },
    null,
    2,
  ),
);
