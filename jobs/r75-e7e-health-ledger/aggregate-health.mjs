// R75：把十年矩阵的 HealthView 账本合并，按预注册门禁对照 CDC/WHO/UN IGME。
//
// 合计率先用合计事件与合计人年重算，不对各世界率做算术平均。
// 门禁见 contract.md §4；样本不足的年龄档只报告，不参与通过/失败。
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';

const matrixArg = process.argv[2];
const prefixArg = process.argv[3];
const IN = matrixArg
  ? path.resolve(matrixArg)
  : path.resolve('jobs/r75-e7e-health-ledger/matrix.json');
const REF = path.resolve('jobs/r75-e7e-health-ledger/reference.json');
const OUT_JSON = path.resolve(
  prefixArg ? `${prefixArg}-aggregate.json` : 'jobs/r75-e7e-health-ledger/health-aggregate.json',
);
const OUT_CSV = path.resolve(
  prefixArg ? `${prefixArg}-bands.csv` : 'jobs/r75-e7e-health-ledger/health-bands.csv',
);
const OUT_MD = path.resolve(
  prefixArg ? `${prefixArg}-summary.md` : 'jobs/r75-e7e-health-ledger/summary.md',
);

const raw = JSON.parse(await readFile(IN, 'utf8'));
const reference = JSON.parse(await readFile(REF, 'utf8'));
const rows = raw.rows.filter((row) => row.health && periodOf(row));
const labels = reference.age_bands.map((band) => band.label);
const cdcRates = reference.age_bands.map((band) => band.cfr_bp);

if (rows.length !== 16) throw new Error(`expected 16 ok worlds, got ${rows.length}`);
if (labels.length !== 5 || cdcRates.length !== 5) throw new Error('reference must have 5 bands');
for (const row of rows) {
  const bands = row.health.age_bands;
  if (bands.length !== 5) throw new Error(`${row.arm} seed=${row.seed}: ${bands.length} bands`);
  for (let index = 0; index < 5; index += 1) {
    if (bands[index].label !== labels[index]) {
      throw new Error(`${row.arm} seed=${row.seed}: band ${index} is ${bands[index].label}`);
    }
  }
}

function byar95(observed) {
  if (observed === 0) return [0, 3.689];
  const lower = observed * (1 - 1 / (9 * observed) - 1.96 / (3 * Math.sqrt(observed))) ** 3;
  const upper =
    (observed + 1) * (1 - 1 / (9 * (observed + 1)) + 1.96 / (3 * Math.sqrt(observed + 1))) ** 3;
  return [Math.max(0, lower), upper];
}

function rate(numerator, denominator, scale) {
  if (!denominator) return null;
  return Number((BigInt(numerator) * BigInt(scale)) / BigInt(denominator));
}

function ciRate(observed, denominator, scale) {
  if (!denominator) return [null, null];
  const [lower, upper] = byar95(observed);
  return [Number(((lower / denominator) * scale).toFixed(4)), Number(((upper / denominator) * scale).toFixed(4))];
}

function sum(selected, get) {
  return selected.reduce((total, row) => total + Number(get(row) || 0), 0);
}

function periodOf(row) {
  return row.period ?? row.demography?.period;
}

function summarize(selected) {
  const person_years_x100 = sum(selected, (row) => periodOf(row).person_years_x100);
  const infections = sum(selected, (row) => row.health.infections);
  const recoveries = sum(selected, (row) => row.health.recoveries);
  const seir_deaths = sum(selected, (row) => row.health.seir_deaths);
  const births = sum(selected, (row) => row.health.births);
  const disease_deaths = sum(selected, (row) => row.health.disease_deaths);
  const maternal_deaths = sum(selected, (row) => row.health.maternal_deaths);
  const infant_deaths = sum(selected, (row) => row.health.infant_deaths);
  const active_cases = sum(selected, (row) => row.health.active_cases);
  const open_cases = sum(selected, (row) => row.health.open_cases);
  const age_missing_infections = sum(selected, (row) => row.health.age_missing_infections);
  const age_missing_deaths = sum(selected, (row) => row.health.age_missing_deaths);
  const pending_disease_deaths = sum(selected, (row) => row.health.pending_disease_deaths);
  const ledger_ok = selected.every((row) => {
    const h = row.health;
    return (
      h.infections >= h.recoveries + h.seir_deaths &&
      h.infections - h.recoveries - h.seir_deaths === h.open_cases &&
      h.active_cases <= h.open_cases &&
      h.seir_deaths >= h.disease_deaths &&
      h.pending_disease_deaths <= h.seir_deaths &&
      h.births === periodOf(row).births &&
      h.age_missing_infections === 0 &&
      h.age_missing_deaths === 0
    );
  });
  const age_bands = labels.map((label, index) => {
    const band_infections = sum(selected, (row) => row.health.age_bands[index].infections);
    const band_deaths = sum(selected, (row) => row.health.age_bands[index].deaths);
    const cdc_cfr_bp = cdcRates[index];
    const expected_deaths = (band_infections * cdc_cfr_bp) / 10_000;
    const [lower, upper] = ciRate(band_deaths, band_infections, 10_000);
    const evaluable = band_infections >= 100 && expected_deaths >= 5;
    return {
      label,
      index,
      infections: band_infections,
      deaths: band_deaths,
      observed_cfr_bp: rate(band_deaths, band_infections, 10_000),
      cdc_cfr_bp,
      expected_deaths: Number(expected_deaths.toFixed(4)),
      ci_low_bp: lower,
      ci_high_bp: upper,
      evaluable,
      includes_cdc: evaluable ? lower <= cdc_cfr_bp && cdc_cfr_bp <= upper : null,
    };
  });
  const age_band_infections = age_bands.reduce((total, band) => total + band.infections, 0);
  const age_band_deaths = age_bands.reduce((total, band) => total + band.deaths, 0);
  const age_bands_reconciled = age_band_infections === infections && age_band_deaths === seir_deaths;
  const incidence_x100 = rate(infections, person_years_x100, 10_000_000);
  const [incidence_low_x100, incidence_high_x100] = ciRate(infections, person_years_x100, 100_000);
  const cfr_bp = rate(seir_deaths, infections, 10_000);
  const [cfr_low_bp, cfr_high_bp] = ciRate(seir_deaths, infections, 10_000);
  const nmr_x100 = rate(infant_deaths, births, 100_000);
  const [nmr_low_x100, nmr_high_x100] = ciRate(infant_deaths, births, 100_000);
  const mmr_x100 = rate(maternal_deaths, births, 10_000_000);
  const [mmr_low_x100, mmr_high_x100] = ciRate(maternal_deaths, births, 10_000_000);

  return {
    worlds: selected.length,
    person_years_x100,
    person_years: Number((person_years_x100 / 100).toFixed(2)),
    infections,
    recoveries,
    seir_deaths,
    births,
    disease_deaths,
    maternal_deaths,
    infant_deaths,
    active_cases,
    open_cases,
    age_missing_infections,
    age_missing_deaths,
    pending_disease_deaths,
    ledger_ok,
    age_band_infections,
    age_band_deaths,
    age_bands_reconciled,
    incidence_per_1000_x100: incidence_x100,
    incidence_per_1000: incidence_x100 === null ? null : Number((incidence_x100 / 100).toFixed(3)),
    incidence_ci_low_x100: incidence_low_x100,
    incidence_ci_high_x100: incidence_high_x100,
    cfr_bp,
    cfr_ci_low_bp: cfr_low_bp,
    cfr_ci_high_bp: cfr_high_bp,
    nmr_per_1000_x100: nmr_x100,
    nmr_per_1000: nmr_x100 === null ? null : Number((nmr_x100 / 100).toFixed(3)),
    nmr_ci_low_x100: nmr_low_x100,
    nmr_ci_high_x100: nmr_high_x100,
    mmr_per_100000_x100: mmr_x100,
    mmr_per_100000: mmr_x100 === null ? null : Number((mmr_x100 / 100).toFixed(3)),
    mmr_ci_low_x100: mmr_low_x100,
    mmr_ci_high_x100: mmr_high_x100,
    age_bands,
  };
}

const combined = summarize(rows);
const by_arm = {};
for (const arm of ['small-10y', 'thousand-10y']) {
  by_arm[arm] = summarize(rows.filter((row) => row.arm === arm));
}

const sample_ok =
  combined.infections >= 1_000 &&
  combined.seir_deaths >= 5 &&
  combined.births >= 500 &&
  combined.infant_deaths >= 1;
const incidence_ok =
  combined.incidence_per_1000 !== null &&
  Math.abs(combined.incidence_per_1000 - reference.incidence_per_1000_per_year) /
    reference.incidence_per_1000_per_year <=
    0.15;
const cfr_ok =
  combined.cfr_ci_low_bp !== null &&
  combined.cfr_bp !== null &&
  combined.cfr_ci_low_bp <= reference.cfr_bp &&
  reference.cfr_bp <= combined.cfr_ci_high_bp;
const nmr_ok =
  combined.nmr_ci_low_x100 !== null &&
  combined.nmr_per_1000_x100 !== null &&
  combined.nmr_ci_low_x100 <= reference.infant_mortality_per_1000 * 100 &&
  reference.infant_mortality_per_1000 * 100 <= combined.nmr_ci_high_x100;
const mmr_evaluable = combined.maternal_deaths >= 1;
const mmr_ok = mmr_evaluable
  ? combined.mmr_ci_low_x100 <= reference.maternal_mortality_per_100000 * 100 &&
    reference.maternal_mortality_per_100000 * 100 <= combined.mmr_ci_high_x100
  : null;
const evaluable_bands = combined.age_bands.filter((band) => band.evaluable);
const age_bands_ok = evaluable_bands.every((band) => band.includes_cdc);
const gate = {
  ledger: combined.ledger_ok && combined.age_bands_reconciled,
  sample: sample_ok,
  incidence: incidence_ok,
  cfr: cfr_ok,
  age_bands: age_bands_ok,
  nmr: nmr_ok,
  mmr: mmr_ok,
  d3: combined.ledger_ok && combined.age_bands_reconciled && sample_ok && incidence_ok && cfr_ok && age_bands_ok && nmr_ok,
};
const notes = [];
if (!sample_ok) notes.push('样本量未达到 §4.2 的最低要求，E7e 只能记未观测。');
if (!cfr_ok) notes.push('总 CFR 的 95% Poisson 区间不含 CDC 13.083 bp。');
if (!nmr_ok) notes.push('NMR 的 95% Poisson 区间不含 UN IGME 2.4/1000。');
if (!age_bands_ok) notes.push('至少一个可判定年龄档的 95% 区间不含 CDC 该档率。');
if (!mmr_evaluable) notes.push('孕产妇死亡为 0，MMR 记未观测，不参与 D3。');
if (evaluable_bands.length === 0) notes.push('没有年龄档同时满足 infections>=100 且期望死亡>=5，年龄别 CFR 全部未观测。');
notes.push('发病率是分布级校准：模拟把一次感染当一例有症状病例，CDC 29,220,522 是同口径有症状估计。');
notes.push('真实接触网络、无症状比例、治疗折减与外部引入率仍是作者规则，不在本 D3 内。');

const output = {
  generated_at: new Date().toISOString(),
  source: IN,
  reference: REF,
  rows_ok: rows.length,
  rows_total: raw.rows.length,
  combined,
  by_arm,
  gate,
  notes,
};
await writeFile(OUT_JSON, `${JSON.stringify(output, null, 2)}\n`, 'utf8');

const csv = [
  'label,infections,deaths,observed_cfr_bp,cdc_cfr_bp,expected_deaths,ci_low_bp,ci_high_bp,evaluable,includes_cdc',
  ...combined.age_bands.map((band) =>
    [
      band.label,
      band.infections,
      band.deaths,
      band.observed_cfr_bp ?? '',
      band.cdc_cfr_bp,
      band.expected_deaths,
      band.ci_low_bp ?? '',
      band.ci_high_bp ?? '',
      band.evaluable,
      band.includes_cdc ?? '',
    ].join(','),
  ),
].join('\n');
await writeFile(OUT_CSV, `${csv}\n`, 'utf8');

const md = [];
md.push('# R75 E7e 健康账本：十年 16 世界');
md.push('');
md.push(`- 世界：${rows.length}/${raw.rows.length} ok；合计 ${combined.person_years.toFixed(2)} 暴露人年。`);
md.push(`- 感染 ${combined.infections}、康复 ${combined.recoveries}、SEIR 病死 ${combined.seir_deaths}、出生 ${combined.births}。`);
md.push(`- 已收口疾病死亡 ${combined.disease_deaths}、孕产妇 ${combined.maternal_deaths}、婴儿 ${combined.infant_deaths}。`);
md.push(`- 观察发病率 **${combined.incidence_per_1000?.toFixed(3)}/1000/年**（CDC ${reference.incidence_per_1000_per_year}，容差 ±15%）。`);
md.push(`- 观察总 CFR **${(combined.cfr_bp / 100).toFixed(2)}%**（${combined.cfr_bp} bp，95% ${combined.cfr_ci_low_bp}–${combined.cfr_ci_high_bp} bp；CDC ${reference.cfr_bp} bp）。`);
md.push(`- 观察 NMR **${combined.nmr_per_1000?.toFixed(3)}/1000**（95% ${(combined.nmr_ci_low_x100 / 100)?.toFixed(3)}–${(combined.nmr_ci_high_x100 / 100)?.toFixed(3)}；UN IGME ${reference.infant_mortality_per_1000}）。`);
md.push(`- 观察 MMR **${combined.mmr_per_100000?.toFixed(3)}/100000**（95% ${(combined.mmr_ci_low_x100 / 100)?.toFixed(3)}–${(combined.mmr_ci_high_x100 / 100)?.toFixed(3)}；WHO ${reference.maternal_mortality_per_100000}）。`);
md.push('');
md.push('## 门禁');
md.push('');
md.push('| 项 | 结果 |');
md.push('|---|---|');
for (const [key, value] of Object.entries(gate)) {
  md.push(`| ${key} | ${value === null ? '未观测' : value ? 'PASS' : 'FAIL'} |`);
}
md.push('');
md.push('## 年龄别 CFR');
md.push('');
md.push('| 档 | 感染 | 病死 | 观察 bp | CDC bp | 期望死亡 | 95% bp | 可判定 | 含 CDC |');
md.push('|---|---:|---:|---:|---:|---:|---|---|---|');
for (const band of combined.age_bands) {
  md.push(
    `| ${band.label} | ${band.infections} | ${band.deaths} | ${band.observed_cfr_bp ?? '—'} | ${band.cdc_cfr_bp} | ${band.expected_deaths} | ${band.ci_low_bp ?? '—'}–${band.ci_high_bp ?? '—'} | ${band.evaluable ? '是' : '否'} | ${band.includes_cdc === null ? '—' : band.includes_cdc ? '是' : '否'} |`,
  );
}
md.push('');
md.push('## 判定');
md.push('');
if (gate.d3) {
  md.push('按契约 §4 预注册门禁，`S6-E7e` **升 D3**。D3 覆盖合计发病率、总 CFR、NMR 与可判定年龄档；未观测年龄档、MMR、真实接触网络与无症状比例仍留在 gap。');
} else {
  md.push('按契约 §4 预注册门禁，`S6-E7e` **维持 D2**。未通过项见上表；不得把未观测项写成通过。');
}
md.push('');
for (const note of notes) md.push(`- ${note}`);
md.push('');
await writeFile(OUT_MD, `${md.join('\n')}\n`, 'utf8');

console.log(JSON.stringify({ out: OUT_JSON, d3: gate.d3, gate, totals: { infections: combined.infections, seir_deaths: combined.seir_deaths, births: combined.births, infant_deaths: combined.infant_deaths } }, null, 2));
