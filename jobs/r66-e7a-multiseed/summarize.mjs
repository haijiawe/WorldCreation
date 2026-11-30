// R66：把 summary.json 汇总成人年、粗出生率、粗死亡率与出生性别比。
//
// 人年用“初始人口 × 年数”的近似；出生数用 being_count - 初始人口，死亡数用
// 初始人口 + 出生数 - alive。所有比率都是每 1,000 人年。
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const root = path.resolve("jobs/r66-e7a-multiseed");
const summary = JSON.parse(await readFile(path.join(root, "summary.json"), "utf8"));

const arms = summary.arms.map((arm) => {
  const rows = summary.rows.filter((row) => row.ok && row.arm === arm.name);
  // 引擎默认 365 天 × 24 tick = 8,760 tick/年；不能用 365 当除数。
  const years = arm.ticks / 8_760;
  const personYears = rows.reduce((sum, row) => sum + arm.beings * years, 0);
  const births = rows.reduce((sum, row) => sum + row.births, 0);
  const deaths = rows.reduce((sum, row) => sum + row.deaths, 0);
  const female = rows.reduce((sum, row) => sum + row.newborns_by_sex.female, 0);
  const male = rows.reduce((sum, row) => sum + row.newborns_by_sex.male, 0);
  return {
    arm: arm.name,
    worlds: rows.length,
    initial_beings: arm.beings,
    ticks: arm.ticks,
    years,
    person_years: personYears,
    births,
    deaths,
    cbr_per_1000: personYears === 0 ? null : Number(((births * 1000) / personYears).toFixed(3)),
    cdr_per_1000: personYears === 0 ? null : Number(((deaths * 1000) / personYears).toFixed(3)),
    newborns_by_sex: { female, male, ratio_male_per_100_female: female === 0 ? null : Number(((male * 100) / female).toFixed(2)) },
    total_events: rows.reduce((sum, row) => sum + row.events, 0),
    total_archive_records: rows.reduce((sum, row) => sum + row.archive_records, 0),
    seconds: Number(rows.reduce((sum, row) => sum + row.seconds, 0).toFixed(2)),
    hashes: rows.map((row) => ({ seed: row.seed, state_hash: row.state_hash })),
  };
});

const totalPersonYears = arms.reduce((sum, arm) => sum + arm.person_years, 0);
const totalBirths = arms.reduce((sum, arm) => sum + arm.births, 0);
const totalDeaths = arms.reduce((sum, arm) => sum + arm.deaths, 0);
const female = arms.reduce((sum, arm) => sum + arm.newborns_by_sex.female, 0);
const male = arms.reduce((sum, arm) => sum + arm.newborns_by_sex.male, 0);
const aggregate = {
  generated_at: new Date().toISOString(),
  reference_switzerland_2024: { cbr_per_1000: 8.7, cdr_per_1000: 7.93 },
  combined: {
    person_years: totalPersonYears,
    births: totalBirths,
    deaths: totalDeaths,
    cbr_per_1000: Number(((totalBirths * 1000) / totalPersonYears).toFixed(3)),
    cdr_per_1000: Number(((totalDeaths * 1000) / totalPersonYears).toFixed(3)),
    newborns_by_sex: { female, male, ratio_male_per_100_female: female === 0 ? null : Number(((male * 100) / female).toFixed(2)) },
  },
  arms,
  replays: summary.replays,
};
await writeFile(path.join(root, "aggregate.json"), JSON.stringify(aggregate, null, 2), "utf8");
console.log(JSON.stringify(aggregate, null, 2));
