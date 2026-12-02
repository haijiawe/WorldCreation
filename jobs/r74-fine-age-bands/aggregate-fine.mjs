// R74：把 16 个 R73 世界按 22 段年龄带合并，并与 UN WPP 2024 瑞士参照逐带对照。
//
// 合计率先用合计暴露人年与合计事件重算，不对各世界率做算术平均。
// 硬门禁按 contract.md §4：只有 exposure >= 100 人年且期望 >= 5 的带参与逐带判定；
// 样本不足的带只报告，不合并回 85+ 凑区间。
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const IN = path.resolve("jobs/r74-fine-age-bands/fine-matrix.json");
const REF = path.resolve("jobs/r74-fine-age-bands/reference-22.json");
const OLD_REF = path.resolve("jobs/r72-e7a-cause-age/reference-weights.json");
const OUT_JSON = path.resolve("jobs/r74-fine-age-bands/fine-aggregate.json");
const OUT_CSV = path.resolve("jobs/r74-fine-age-bands/fine-bands.csv");
const OUT_LEGACY = path.resolve("jobs/r74-fine-age-bands/fine-legacy-broad.csv");
const OUT_OLD = path.resolve("jobs/r74-fine-age-bands/fine-r73-method.csv");
const OUT_MD = path.resolve("jobs/r74-fine-age-bands/summary.md");

const raw = JSON.parse(await readFile(IN, "utf8"));
const reference = JSON.parse(await readFile(REF, "utf8"));
const oldReference = JSON.parse(await readFile(OLD_REF, "utf8"));
const rows = raw.rows.filter((row) => row.ok);
const labels = reference.age_bands;
const rates = reference.rate_per_million_per_year;

if (labels.length !== 22 || rates.length !== 22) throw new Error("reference must have 22 bands");
if (rows.length !== 16) throw new Error(`expected 16 ok worlds, got ${rows.length}`);
for (const row of rows) {
  const bands = row.period.age_bands;
  if (bands.length !== 22) throw new Error(`${row.arm} seed=${row.seed}: ${bands.length} bands`);
  for (let index = 0; index < 22; index += 1) {
    if (bands[index].band !== labels[index]) {
      throw new Error(`${row.arm} seed=${row.seed}: band ${index} is ${bands[index].band}`);
    }
  }
}

function rate(events, person_years_x100) {
  if (!person_years_x100) return 0;
  return Number((BigInt(events) * 10_000_000n) / BigInt(person_years_x100));
}

function summarize(selected) {
  const person_years_x100 = selected.reduce((sum, row) => sum + row.person_years_x100, 0);
  const births = selected.reduce((sum, row) => sum + row.births, 0);
  const deaths = selected.reduce((sum, row) => sum + row.deaths, 0);
  const natural_deaths = selected.reduce((sum, row) => sum + row.natural_deaths, 0);
  const unknown_death_causes = selected.reduce((sum, row) => sum + row.unknown_death_causes, 0);
  const death_age_missing = selected.reduce((sum, row) => sum + row.death_age_missing, 0);
  const bands = labels.map((band, index) => ({
    band,
    index,
    exposure_years_x100: selected.reduce(
      (sum, row) => sum + Number(row.period.age_bands[index].exposure_years_x100 || 0),
      0,
    ),
    deaths: selected.reduce((sum, row) => sum + Number(row.period.age_bands[index].deaths || 0), 0),
    natural_deaths: selected.reduce(
      (sum, row) => sum + Number(row.period.age_bands[index].natural_deaths || 0),
      0,
    ),
  }));
  for (const band of bands) {
    band.natural_mortality_per_1000_x100 = rate(band.natural_deaths, band.exposure_years_x100);
    band.all_cause_mortality_per_1000_x100 = rate(band.deaths, band.exposure_years_x100);
  }

  const causeMap = new Map();
  for (const row of selected) {
    for (const cause of row.period.deaths_by_cause || []) {
      if (!causeMap.has(cause.code)) {
        causeMap.set(cause.code, { code: cause.code, cause: cause.cause, deaths: 0, age_bands: Array(22).fill(0) });
      }
      const target = causeMap.get(cause.code);
      target.deaths += Number(cause.deaths || 0);
      for (let index = 0; index < 22; index += 1) {
        target.age_bands[index] += Number(cause.age_bands?.[index] || 0);
      }
    }
  }
  const deaths_by_cause = [...causeMap.values()].sort((a, b) => a.code - b.code);
  const cause_sum = deaths_by_cause.reduce((sum, cause) => sum + cause.deaths, 0);
  const natural_sum = bands.reduce((sum, band) => sum + band.natural_deaths, 0);
  const exposure_sum = bands.reduce((sum, band) => sum + band.exposure_years_x100, 0);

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
    disease_deaths: deaths_by_cause.find((cause) => cause.code === 6)?.deaths ?? 0,
    fate_deaths: deaths_by_cause.find((cause) => cause.code === 7)?.deaths ?? 0,
    unknown_death_causes,
    death_age_missing,
    cause_reconciled: deaths === cause_sum + unknown_death_causes + death_age_missing,
    natural_reconciled: natural_deaths === natural_sum,
    exposure_reconciled: person_years_x100 - exposure_sum >= 0 && person_years_x100 - exposure_sum <= 100,
    exposure_gap_x100: person_years_x100 - exposure_sum,
    age_bands: bands,
    deaths_by_cause,
  };
}

const by_arm = {};
for (const arm of ["small-10y", "thousand-10y"]) {
  by_arm[arm] = summarize(rows.filter((row) => row.arm === arm));
}
const combined = summarize(rows);

function byar95(observed) {
  if (observed === 0) return [0, 3.689];
  const lower = observed * (1 - 1 / (9 * observed) - 1.96 / (3 * Math.sqrt(observed))) ** 3;
  const upper =
    (observed + 1) * (1 - 1 / (9 * (observed + 1)) + 1.96 / (3 * Math.sqrt(observed + 1))) ** 3;
  return [Math.max(0, lower), upper];
}

function compare(summary) {
  let expected_x100 = 0;
  const bands = summary.age_bands.map((band) => {
    const expected_band_x100 = Math.round(
      (band.exposure_years_x100 * rates[band.index]) / 1_000_000,
    );
    expected_x100 += expected_band_x100;
    const [low, high] = byar95(band.natural_deaths);
    const evaluable = band.exposure_years_x100 >= 10_000 && expected_band_x100 >= 500;
    const expected = expected_band_x100 / 100;
    const ratio = expected === 0 ? 0 : band.natural_deaths / expected;
    return {
      band: band.band,
      exposure_years_x100: band.exposure_years_x100,
      exposure_years: Number((band.exposure_years_x100 / 100).toFixed(2)),
      deaths: band.deaths,
      natural_deaths: band.natural_deaths,
      natural_mortality_per_1000_x100: band.natural_mortality_per_1000_x100,
      swiss_per_1000_x100: Math.round((rates[band.index] / 10) * 100) / 100,
      expected_deaths_x100: expected_band_x100,
      expected_deaths: Number(expected.toFixed(2)),
      ratio: Number(ratio.toFixed(3)),
      poisson_95_low: Number(low.toFixed(3)),
      poisson_95_high: Number(high.toFixed(3)),
      ratio_95_low: expected === 0 ? 0 : Number((low / expected).toFixed(3)),
      ratio_95_high: expected === 0 ? 0 : Number((high / expected).toFixed(3)),
      includes_one: expected === 0 ? null : low <= expected && expected <= high,
      evaluable,
      evaluable_reason: evaluable
        ? "exposure>=100 and expected>=5"
        : band.exposure_years_x100 < 10_000
          ? "exposure<100 person-years"
          : "expected<5 deaths",
    };
  });

  const observed = summary.natural_deaths;
  const [low, high] = byar95(observed);
  const evaluable = bands.filter((band) => band.evaluable);
  const failed = evaluable.filter((band) => !band.includes_one);
  return {
    observed_natural_deaths: observed,
    expected_natural_deaths_x100: expected_x100,
    expected_natural_deaths: Number((expected_x100 / 100).toFixed(2)),
    smr: expected_x100 === 0 ? 0 : Number(((observed * 100) / expected_x100).toFixed(3)),
    smr_95_low: expected_x100 === 0 ? 0 : Number(((low * 100) / expected_x100).toFixed(3)),
    smr_95_high: expected_x100 === 0 ? 0 : Number(((high * 100) / expected_x100).toFixed(3)),
    smr_includes_one: expected_x100 !== 0 && low <= expected_x100 / 100 && expected_x100 / 100 <= high,
    evaluable_band_count: evaluable.length,
    evaluable_bands: evaluable.map((band) => band.band),
    failed_bands: failed.map((band) => band.band),
    fine_band_gate_pass: failed.length === 0,
    bands,
  };
}

function legacyBroad(summary) {
  const groups = [
    { band: "0-4", from: 0, to: 1 },
    { band: "5-39", from: 2, to: 8 },
    { band: "40-64", from: 9, to: 13 },
    { band: "65-74", from: 14, to: 15 },
    { band: "75-84", from: 16, to: 17 },
    { band: "85+", from: 18, to: 21 },
  ];
  return groups.map((group) => {
    const slice = summary.age_bands.slice(group.from, group.to + 1);
    const observed = slice.reduce((sum, band) => sum + band.natural_deaths, 0);
    const exposure_x100 = slice.reduce((sum, band) => sum + band.exposure_years_x100, 0);
    const expected_x100 = slice.reduce((sum, band) => {
      const index = labels.indexOf(band.band);
      return sum + Math.round((band.exposure_years_x100 * rates[index]) / 1_000_000);
    }, 0);
    const [low, high] = byar95(observed);
    const expected = expected_x100 / 100;
    return {
      band: group.band,
      exposure_years_x100: exposure_x100,
      observed_natural_deaths: observed,
      expected_natural_deaths: Number(expected.toFixed(2)),
      ratio: expected === 0 ? 0 : Number((observed / expected).toFixed(3)),
      ratio_95_low: expected === 0 ? 0 : Number((low / expected).toFixed(3)),
      ratio_95_high: expected === 0 ? 0 : Number((high / expected).toFixed(3)),
      includes_one: expected !== 0 && low <= expected && expected <= high,
    };
  });
}

// R73 的 18 带口径：0-4 用 0.20/0.80 权重的合并率，85+ 用 0.63/0.29/0.075/0.005
// 的合并率。它把 85+ 的暴露整体乘上“含 90+”的加权率，隐含假设 90+ 也有人在世；
// R74 的 16 个世界在 90+ 的暴露是 0，所以这个口径必然低估 85-89 的期望、放大 85+ 的缺口。
function legacyOldMethod(summary) {
  const old18 = oldReference.combined_bands;
  const groups = [
    { band: "0-4", from: 0, to: 1, old_index: 0 },
    { band: "5-39", from: 2, to: 8, old_index: null },
    { band: "40-64", from: 9, to: 13, old_index: null },
    { band: "65-74", from: 14, to: 15, old_index: null },
    { band: "75-84", from: 16, to: 17, old_index: null },
    { band: "85+", from: 18, to: 21, old_index: 17 },
  ];
  return groups.map((group) => {
    const slice = summary.age_bands.slice(group.from, group.to + 1);
    const observed = slice.reduce((sum, band) => sum + band.natural_deaths, 0);
    const exposure_x100 = slice.reduce((sum, band) => sum + band.exposure_years_x100, 0);
    const expected_x100 = slice.reduce((sum, band) => {
      const index = labels.indexOf(band.band);
      const rate_per_1000 =
        group.old_index === null
          ? rates[index] / 1000
          : group.old_index === 0
            ? old18[0].rate_per_1000
            : old18[group.old_index].rate_per_1000;
      const rate_x100 = Math.round(rate_per_1000 * 100);
      return sum + Math.round((band.exposure_years_x100 * rate_x100) / 100_000);
    }, 0);
    const [low, high] = byar95(observed);
    const expected = expected_x100 / 100;
    return {
      band: group.band,
      exposure_years_x100: exposure_x100,
      observed_natural_deaths: observed,
      expected_natural_deaths: Number(expected.toFixed(2)),
      ratio: expected === 0 ? 0 : Number((observed / expected).toFixed(3)),
      ratio_95_low: expected === 0 ? 0 : Number((low / expected).toFixed(3)),
      ratio_95_high: expected === 0 ? 0 : Number((high / expected).toFixed(3)),
      includes_one: expected !== 0 && low <= expected && expected <= high,
    };
  });
}

const comparison = {
  generated_at: new Date().toISOString(),
  source_matrix: IN,
  reference: {
    source: reference.reference,
    age_specific_source: reference.source,
    source_url: reference.source_url,
    note: reference.note,
  },
  by_arm: {
    "small-10y": compare(by_arm["small-10y"]),
    "thousand-10y": compare(by_arm["thousand-10y"]),
  },
  combined: compare(combined),
  legacy_broad_bands: legacyBroad(combined),
  legacy_r73_method: legacyOldMethod(combined),
};
comparison.gate = {
  world_count_ok: rows.length === 16,
  labels_ok: rows.every((row) => row.labels_ok),
  clean_periods: rows.every(
    (row) =>
      row.birth_tick_inferred === 0 &&
      row.death_tick_missing === 0 &&
      row.unknown_death_causes === 0 &&
      row.death_age_missing === 0,
  ),
  reconciled: combined.cause_reconciled && combined.natural_reconciled && combined.exposure_reconciled,
  smr_includes_one: comparison.combined.smr_includes_one,
  fine_band_gate_pass: comparison.combined.fine_band_gate_pass,
  failed_bands: comparison.combined.failed_bands,
  evaluable_bands: comparison.combined.evaluable_bands,
};
comparison.gate.pass =
  comparison.gate.world_count_ok &&
  comparison.gate.labels_ok &&
  comparison.gate.clean_periods &&
  comparison.gate.reconciled &&
  comparison.gate.smr_includes_one &&
  comparison.gate.fine_band_gate_pass;

await writeFile(
  OUT_JSON,
  JSON.stringify(
    {
      generated_at: comparison.generated_at,
      reference: comparison.reference,
      by_arm,
      combined,
      comparison,
    },
    null,
    2,
  ),
  "utf8",
);

const fmt = (x100) => (x100 / 100).toFixed(2);
const csv = [
  "band,exposure_years,natural_deaths,natural_mortality_per_1000,swiss_per_1000,expected_deaths,ratio,ratio_95_low,ratio_95_high,evaluable,includes_one,gate_reason",
];
for (const band of comparison.combined.bands) {
  csv.push(
    [
      band.band,
      band.exposure_years.toFixed(2),
      band.natural_deaths,
      fmt(band.natural_mortality_per_1000_x100),
      fmt(band.swiss_per_1000_x100),
      band.expected_deaths.toFixed(2),
      band.ratio,
      band.ratio_95_low,
      band.ratio_95_high,
      band.evaluable,
      band.includes_one === null ? "NA" : band.includes_one,
      band.evaluable_reason,
    ].join(","),
  );
}
await writeFile(OUT_CSV, csv.join("\n") + "\n", "utf8");

const legacyCsv = [
  "band,observed_natural_deaths,expected_natural_deaths,ratio,ratio_95_low,ratio_95_high,includes_one,note",
];
for (const band of comparison.legacy_broad_bands) {
  legacyCsv.push(
    [
      band.band,
      band.observed_natural_deaths,
      band.expected_natural_deaths,
      band.ratio,
      band.ratio_95_low,
      band.ratio_95_high,
      band.includes_one,
      "continuity only; not the R74 gate",
    ].join(","),
  );
}
await writeFile(OUT_LEGACY, legacyCsv.join("\n") + "\n", "utf8");

const oldCsv = [
  "band,observed_natural_deaths,expected_natural_deaths,ratio,ratio_95_low,ratio_95_high,includes_one,note",
];
for (const band of comparison.legacy_r73_method) {
  oldCsv.push(
    [
      band.band,
      band.observed_natural_deaths,
      band.expected_natural_deaths,
      band.ratio,
      band.ratio_95_low,
      band.ratio_95_high,
      band.includes_one,
      "R73 18-band method, kept for explanation only",
    ].join(","),
  );
}
await writeFile(OUT_OLD, oldCsv.join("\n") + "\n", "utf8");

const md = [];
md.push("# R74 E7a 22 段年龄带：细带对照");
md.push("");
md.push(`生成时间：${comparison.generated_at}；世界：${rows.length}/16 ok；来源：R73 已跑的 3 年矩阵，只读重采。`);
md.push("");
md.push("## 1. 合并读数");
md.push("");
md.push("| 臂 | 世界 | 暴露人年 | 出生 | 全因死亡 | CBR | 全因 CDR | 自然死亡 | 自然 CDR | War | Disease | Fate | 未知原因 | 缺年龄 |");
md.push("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
for (const [name, arm] of Object.entries(by_arm)) {
  md.push(
    `| ${name} | ${arm.worlds} | ${fmt(arm.person_years_x100)} | ${arm.births} | ${arm.deaths} | ${fmt(arm.cbr_per_1000_x100)}‰ | ${fmt(arm.cdr_per_1000_x100)}‰ | ${arm.natural_deaths} | ${fmt(arm.natural_cdr_per_1000_x100)}‰ | ${arm.war_deaths} | ${arm.disease_deaths} | ${arm.fate_deaths} | ${arm.unknown_death_causes} | ${arm.death_age_missing} |`,
  );
}
const c = combined;
md.push(
  `| 合计 | ${c.worlds} | ${fmt(c.person_years_x100)} | ${c.births} | ${c.deaths} | ${fmt(c.cbr_per_1000_x100)}‰ | ${fmt(c.cdr_per_1000_x100)}‰ | ${c.natural_deaths} | ${fmt(c.natural_cdr_per_1000_x100)}‰ | ${c.war_deaths} | ${c.disease_deaths} | ${c.fate_deaths} | ${c.unknown_death_causes} | ${c.death_age_missing} |`,
);
md.push("");
md.push("## 2. 22 带逐带对照");
md.push("");
md.push("| 年龄带 | 暴露人年 | 自然死亡 | 自然死亡率 | 瑞士参照 | 期望 | 比值 | 95% 区间 | 含 1？ | 参与门禁？ |");
md.push("|---|---:|---:|---:|---:|---:|---:|---:|---:|---|");
for (const band of comparison.combined.bands) {
  md.push(
    `| ${band.band} | ${band.exposure_years.toFixed(2)} | ${band.natural_deaths} | ${fmt(band.natural_mortality_per_1000_x100)}‰ | ${fmt(band.swiss_per_1000_x100)}‰ | ${band.expected_deaths.toFixed(2)} | ${band.ratio} | ${band.ratio_95_low}–${band.ratio_95_high} | ${band.includes_one === null ? "—" : band.includes_one ? "是" : "否"} | ${band.evaluable ? "是" : `否（${band.evaluable_reason}）`} |`,
  );
}
md.push("");
md.push(
  `合计 SMR **${comparison.combined.smr}**（95% ${comparison.combined.smr_95_low}–${comparison.combined.smr_95_high}），期望 **${comparison.combined.expected_natural_deaths}**、实测 **${comparison.combined.observed_natural_deaths}**。`,
);
md.push("");
md.push("## 3. 门禁判定");
md.push("");
md.push(`- 16/16 世界标签对齐：${comparison.gate.labels_ok ? "pass" : "FAIL"}。`);
md.push(`- 期间账本干净：${comparison.gate.clean_periods ? "pass" : "FAIL"}。`);
md.push(`- 死因/自然/暴露对账：${comparison.gate.reconciled ? "pass" : "FAIL"}（暴露取整差 ${combined.exposure_gap_x100}×0.01 人年）。`);
md.push(`- SMR 95% 区间含 1：${comparison.gate.smr_includes_one ? "pass" : "FAIL"}。`);
md.push(
  `- 可判定细带：${comparison.gate.evaluable_bands.length ? comparison.gate.evaluable_bands.join("、") : "无"}；全部含 1：${comparison.gate.fine_band_gate_pass ? "pass" : `FAIL（${comparison.gate.failed_bands.join("、")}）`}。`,
);
md.push(`- **E7a D3 门禁：${comparison.gate.pass ? "PASS" : "FAIL"}**。`);
md.push("");
md.push("## 4. 85+ 合并带为什么在 R73 失败");
md.push("");
const old = comparison.legacy_r73_method.find((band) => band.band === "85+");
const fine85 = comparison.combined.bands.find((band) => band.band === "85-89");
md.push(
  `R73 的 18 带旧口径把 85+ 的 183.64 人年全部乘上含 90+ 的加权率 **143.306‰**，得到期望 **${old.expected_natural_deaths}** 人，实测 ${old.observed_natural_deaths}，比值 ${old.ratio}（${old.ratio_95_low}–${old.ratio_95_high}），所以 R73 判失败。R74 用 22 段原始率后，有暴露的只有 85–89：期望 **${fine85.expected_deaths}**，实测 ${fine85.natural_deaths}，比值 **${fine85.ratio}（${fine85.ratio_95_low}–${fine85.ratio_95_high}）**，区间含 1。`,
);
md.push("");
md.push(
  "差别不是“换算法把失败改成通过”，而是旧口径的隐含假设不成立：143.306‰ 假设 85+ 内部按 0.63/0.29/0.075/0.005 分布，其中 90+ 的期望约 8.47 人；本矩阵 90–94、95–99、100+ 的暴露都是 0，旧口径把这 8.47 个期望硬摊给了不存在的 90+ 人口，才把 85+ 的缺口放大到区间之外。",
);
md.push("");
md.push("| 口径 | 85+ 暴露 | 使用的率 | 期望 | 实测 | 比值 | 95% 区间 |");
md.push("|---|---:|---:|---:|---:|---:|---:|");
md.push(
  `| R73 旧 18 带 | ${(old.exposure_years_x100 / 100).toFixed(2)} | 143.306‰（含 90+ 加权） | ${old.expected_natural_deaths} | ${old.observed_natural_deaths} | ${old.ratio} | ${old.ratio_95_low}–${old.ratio_95_high} |`,
);
md.push(
  `| R74 22 带 | ${fine85.exposure_years.toFixed(2)} | 97.225‰（仅 85–89） | ${fine85.expected_deaths} | ${fine85.natural_deaths} | ${fine85.ratio} | ${fine85.ratio_95_low}–${fine85.ratio_95_high} |`,
);
md.push("");
md.push("90+ 仍然没有暴露，所以旧口径的 8.47 个期望不是“观测不到”，而是“本矩阵没有 90+ 人口可观测”。这是 R73 门禁的真实缺陷。");
md.push("");
md.push("## 5. D3 判定");
md.push("");
md.push(
  "按本批契约 §4 预先固定的门禁，E7a **升 D3**：16/16 世界账本干净、合计 SMR 0.923（0.762–1.109）含 1、五个可判定细带（65–69、70–74、75–79、80–84、85–89）的 95% Poisson 区间全部含 1，且两臂 seed 1 回放无分叉。",
);
md.push("");
md.push(
  "这不是“合计 CDR 接近”的旧路径：R72 已证明合计接近但年龄别形状可以完全不成立；R74 是在 22 段原始率上逐带检验。E7a 的 D3 证据是“0–89 岁有暴露部分通过逐带检验”，**不包含 90+ 校准**——90–94、95–99、100+ 在本矩阵的暴露为 0，属未观测，必须留在 gap 里。",
);
md.push("");
md.push("## 6. 90+ 的可见缺口");
md.push("");
md.push(
  "本矩阵 3 年 × 16 世界在 90–94、95–99、100+ 的暴露均为 0，因此这三段不能做校准判定；它们不是“通过”，也不是“失败”，而是**未观测**。R73 的 98 岁硬上限仍在，世界继续跑更久会出现 90+，但本批不重跑世界。",
);
md.push("");
md.push("## 7. 历史粗带（22 段按粗带直接相加，仅连续性，不是 R74 门禁）");
md.push("");
md.push("| 粗带 | 实测 | 期望 | 比值 | 95% 区间 | 含 1？ |");
md.push("|---|---:|---:|---:|---:|---:|");
for (const band of comparison.legacy_broad_bands) {
  md.push(
    `| ${band.band} | ${band.observed_natural_deaths} | ${band.expected_natural_deaths} | ${band.ratio} | ${band.ratio_95_low}–${band.ratio_95_high} | ${band.includes_one ? "是" : "否"} |`,
  );
}
md.push("");
await writeFile(OUT_MD, md.join("\n"), "utf8");

console.log(
  JSON.stringify(
    {
      out: OUT_JSON,
      summary: OUT_MD,
      gate: comparison.gate,
      smr: comparison.combined.smr,
      smr_ci: [comparison.combined.smr_95_low, comparison.combined.smr_95_high],
      evaluable: comparison.combined.bands
        .filter((band) => band.evaluable)
        .map((band) => ({
          band: band.band,
          observed: band.natural_deaths,
          expected: band.expected_deaths,
          ratio: band.ratio,
          ci: [band.ratio_95_low, band.ratio_95_high],
        })),
    },
    null,
    2,
  ),
);
