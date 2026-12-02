// R72：读取 16 个 R71 十年世界的 `worldctl info`，只取人口期间账本。
//
// 不 tick、不 new、不删 `.tmp/r71`。每个世界一次 info，失败就记录失败，不伪造。
import { execFileSync } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const WORLDCTL = path.resolve("target/release/worldctl.exe");
const ROOT = path.resolve(".tmp/r71");
const OUT = path.resolve("jobs/r72-e7a-cause-age/cross.json");

const arms = [
  { name: "small-10y", beings: 28 },
  { name: "thousand-10y", beings: 1000 },
];

function reconcile(period) {
  const rows = period.deaths_by_cause ?? [];
  const cause_sum = rows.reduce((sum, row) => sum + row.deaths, 0);
  const cause_reconciled =
    period.deaths === cause_sum + period.unknown_death_causes + period.death_age_missing;
  const natural_sum = (period.age_bands ?? []).reduce(
    (sum, band) => sum + band.natural_deaths,
    0,
  );
  const natural_reconciled = period.natural_deaths === natural_sum;
  const bands_ok =
    (period.age_bands ?? []).length === 18 &&
    rows.every((row) => (row.age_bands ?? []).length === 18);
  return { cause_sum, natural_sum, cause_reconciled, natural_reconciled, bands_ok };
}

const rows = [];
for (const arm of arms) {
  for (let seed = 1; seed <= 8; seed += 1) {
    const dir = path.join(ROOT, `${arm.name}-seed-${seed}`);
    const row = {
      arm: arm.name,
      seed,
      beings: arm.beings,
      ok: false,
      stage: "info",
      error: null,
      tick: null,
      alive: null,
      being_count: null,
      state_hash: null,
      period: null,
      reconcile: null,
    };
    try {
      const stdout = execFileSync(WORLDCTL, ["info", "--world-dir", dir], {
        encoding: "utf8",
        maxBuffer: 16 * 1024 * 1024,
        windowsHide: true,
      });
      const info = JSON.parse(stdout);
      const period = info.demography?.period;
      if (!period) {
        row.error = "demography.period missing";
      } else {
        row.tick = Number(info.tick);
        row.alive = info.alive_count;
        row.being_count = info.being_count;
        row.state_hash = info.state_hash;
        row.period = period;
        row.reconcile = reconcile(period);
        const period_clean =
          period.birth_tick_inferred === 0 && period.death_tick_missing === 0;
        row.ok =
          row.reconcile.cause_reconciled &&
          row.reconcile.natural_reconciled &&
          row.reconcile.bands_ok &&
          period_clean;
        if (!row.ok) {
          row.stage = "reconcile";
          row.error = JSON.stringify({ period_clean, ...row.reconcile });
        } else {
          row.stage = "done";
        }
      }
    } catch (error) {
      row.error = String(error?.stderr ?? error?.message ?? error);
    }
    rows.push(row);
    console.error(
      `${row.arm} seed ${row.seed}: ${row.ok ? "ok" : "FAIL"} ${row.error ?? ""}`,
    );
  }
}

await mkdir(path.dirname(OUT), { recursive: true });
const summary = {
  generated_at: new Date().toISOString(),
  worldctl: WORLDCTL,
  total: rows.length,
  ok: rows.filter((row) => row.ok).length,
  rows,
};
await writeFile(OUT, JSON.stringify(summary, null, 2), "utf8");
console.log(JSON.stringify({ out: OUT, ok: summary.ok, total: summary.total }));
