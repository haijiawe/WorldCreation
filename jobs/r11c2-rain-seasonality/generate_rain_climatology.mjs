// 从 Alptal 派生 JSON 生成 Rust 静态气候表。只读 JSON，不碰运行路径。
// 用法：node jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';

const statsPath = 'crates/world-sim/tests/data/alptal_daily_stats.json';
const outPath = 'crates/world-sim/src/systems/rain_climatology.rs';
const stats = JSON.parse(readFileSync(statsPath, 'utf8'));

const months = Array.from({ length: 12 }, (_, index) => stats.monthly[String(index + 1)]);
const histogram = stats.rain_histogram_mm.counts;
const histogramTotal = stats.rain_histogram_mm.total_days;
const dryHazard = stats.dry_run_hazard_per_mille;

if (months.length !== 12) throw new Error('月度表不是 12 项');
if (histogram.length !== 160) throw new Error('强度直方图不是 160 桶');
if (histogram.reduce((sum, count) => sum + count, 0) !== histogramTotal) {
  throw new Error('强度直方图总数与 total_days 不一致');
}
if (histogramTotal !== stats.wet_days) throw new Error('直方图总数与 wet_days 不一致');
if (dryHazard.max_run < dryHazard.tail_start) throw new Error('连旱风险表没有尾部');
if (dryHazard.per_mille.length !== dryHazard.max_run - dryHazard.tail_start + 1) {
  throw new Error('连旱风险表长度与 tail_start/max_run 不一致');
}

const array = (name, values, type, perLine = 12) => {
  const lines = [];
  for (let index = 0; index < values.length; index += perLine) {
    lines.push(`    ${values.slice(index, index + perLine).join(', ')},`);
  }
  return `pub(crate) const ${name}: [${type}; ${values.length}] = [\n${lines.join('\n')}\n];\n`;
};

const text = `//! Alptal 日雨气候表（R11c2/R11c3）：月度湿干转移、湿润日强度直方图与连旱尾风险。
//!
//! **本文件由 \`jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs\` 生成，不要手改。**
//! 输入是 \`crates/world-sim/tests/data/alptal_daily_stats.json\`，该 JSON 由
//! \`jobs/r11b-rain-calibration/derive_daily_stats.py --write\` 从 EnviDat
//! \`10.16904/envidat.380\` 的 \`alptal_met.xlsx\` 派生（1978–2025，48 个完整年，17,521 天）。
//!
//! 这里只有整数常量，不读文件、不依赖状态；月份索引 0 = 一月，11 = 十二月。
//! \`RAIN_HISTOGRAM_MM[i]\` 是“湿润日四舍五入到 i+1 mm”的天数，抽样按计数累计，
//! 因此 160 mm 桶的概率与真实数据一致，不会被“均匀分位”放大。
//! \`DRY_RUN_HAZARD_PER_MILLE[i]\` 是干段已经持续 \`tail_start + i\` 天时“当天转湿”的
//! 实测风险；前 14 天仍用月度 dry_to_wet，只有长旱尾才交给这张表。

${array('MONTH_INITIAL_WET_PER_MILLE', months.map((month) => month.initial_wet_per_mille), 'u32')}
${array('MONTH_WET_TO_WET_PER_MILLE', months.map((month) => month.transitions_per_mille.wet_to_wet), 'u32')}
${array('MONTH_DRY_TO_WET_PER_MILLE', months.map((month) => month.transitions_per_mille.dry_to_wet), 'u32')}
${array('RAIN_HISTOGRAM_MM', histogram, 'u32', 20)}
${array('DRY_RUN_HAZARD_PER_MILLE', dryHazard.per_mille, 'u32', 11)}
pub(crate) const RAIN_HISTOGRAM_TOTAL: u32 = ${histogramTotal};
pub(crate) const DRY_RUN_TAIL_START: u32 = ${dryHazard.tail_start};
pub(crate) const DRY_RUN_TAIL_END: u32 = ${dryHazard.max_run};
`;

writeFileSync(outPath, text);
// 生成后立即按仓库的 rustfmt 配置排版；否则 `cargo fmt --check` 会因为数组换行位置报红。
execFileSync('rustfmt', ['--edition', '2024', outPath], { stdio: 'inherit' });
console.log(`wrote ${outPath}`);
