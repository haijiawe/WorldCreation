// R78 多年矩阵汇总：只读 worldctl info 的输出，不重算模拟。
// 用法：node jobs/r78-topsoil/collect-matrix.mjs
import { readFileSync, writeFileSync } from "node:fs";

const inputs = [
  ["1y", "jobs/r78-topsoil/info-seed1.json"],
  ["5y", "jobs/r78-topsoil/info-long-5y.json"],
  ["10y", "jobs/r78-topsoil/info-long-10y.json"],
  ["20y", "jobs/r78-topsoil/info-long-20y.json"],
  ["25y", "jobs/r78-topsoil/info-long-25y.json"],
  ["30y", "jobs/r78-topsoil/info-long-30y.json"],
];

const rows = inputs.map(([year, path]) => {
  const info = JSON.parse(readFileSync(path, "utf8"));
  return {
    year,
    tick: info.tick,
    state_hash: info.state_hash,
    alive: info.alive_count,
    being: info.being_count,
    events: info.event_count,
    treasury: info.treasury,
    archive_records: info.archive_records,
    archive_bytes: info.archive_bytes,
    period: info.demography?.period
      ? {
          person_years_x100: info.demography.period.person_years_x100,
          births: info.demography.period.births,
          deaths: info.demography.period.deaths,
          natural_deaths: info.demography.period.natural_deaths,
        }
      : null,
    soil: Object.fromEntries(
      (info.soil ?? []).map((row) => [
        row.region,
        {
          depth_mm_x100: row.topsoil_mm_x100,
          loss_t_per_ha_x100: row.topsoil_loss_t_per_ha_x100,
          depth_factor_bp: row.topsoil_depth_factor_bp,
          farming_soil_bp: row.farming_soil_bp,
        },
      ]),
    ),
  };
});

writeFileSync("jobs/r78-topsoil/matrix.json", JSON.stringify({ rows }, null, 2) + "\n");
console.log(`wrote ${rows.length} rows`);
