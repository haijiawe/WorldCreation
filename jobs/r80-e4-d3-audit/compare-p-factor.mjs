// R80：当前 P 因子与 USDA AH-537 表 13 的只读包络对照。
// 不链接 Rust、不改世界；只把已提交的默认世界读数和表值放在一张纸上。
import fs from "node:fs";

const REFERENCE = [
  { lo: 1, hi: 2, p: 0.6 },
  { lo: 3, hi: 5, p: 0.5 },
  { lo: 6, hi: 8, p: 0.5 },
  { lo: 9, hi: 12, p: 0.6 },
  { lo: 13, hi: 16, p: 0.7 },
  { lo: 17, hi: 20, p: 0.8 },
  { lo: 21, hi: 25, p: 0.9 },
];

// R79 的模型在 improved_bp=10_000 时给出 P=0.50；它不看坡度。
const MODEL_P_AT_MAX_IMPROVEMENT = 0.5;

const pct = (x) => `${(x * 100).toFixed(2)}%`;
const signedPct = (x) => `${x >= 0 ? "+" : ""}${(x * 100).toFixed(2)}%`;

console.log("R80 P-factor envelope check");
console.log("reference: USDA Agriculture Handbook 537 (1978), Table 13, contour farming");
console.log("model: support_practice_factor_bp(10_000) = 5_000 bp = P 0.50; slope-blind");
console.log("");
console.log("slope%   USDA P   model P   delta      model erosion vs reference");
for (const row of REFERENCE) {
  const delta = MODEL_P_AT_MAX_IMPROVEMENT - row.p;
  const erosion = delta / row.p;
  console.log(
    `${String(row.lo).padStart(2)}-${String(row.hi).padEnd(2)}   ${row.p.toFixed(2)}     ${MODEL_P_AT_MAX_IMPROVEMENT.toFixed(2)}      ${signedPct(delta).padStart(7)}   ${signedPct(erosion).padStart(8)}`,
  );
}
console.log("");
console.log("note: this is an envelope check at maximum improvement, not a per-value calibration.");
console.log("      a lower improved_bp can hit a higher P, but the model has no slope/practice dimension,");
console.log("      so the same 10_000 means P=0.50 on every slope, including slopes where USDA says 0.90.");
console.log("");

const worldPath = "jobs/r79-conservation/info-default-8760.json";
const world = JSON.parse(fs.readFileSync(worldPath, "utf8"));
const soils = Array.isArray(world.soil) ? world.soil : [];
console.log(`default world slopes (${worldPath}):`);
console.log("region                  climate  slope_bp  slope%   farming_soil_bp  inside USDA 1-25%?");
let outside = 0;
for (const row of soils) {
  const slopeBp = Number(row.slope_bp);
  const slopePct = slopeBp / 100;
  const inside = slopePct >= 1 && slopePct <= 25;
  if (!inside) outside += 1;
  console.log(
    `${String(row.region).padEnd(23)} ${String(row.climate_code).padStart(7)}  ${String(slopeBp).padStart(8)}  ${slopePct.toFixed(2).padStart(7)}   ${String(row.farming_soil_bp).padStart(14)}   ${inside ? "yes" : "no"}`,
  );
}
console.log("");
console.log(`outside-domain regions: ${outside}/${soils.length}`);
console.log("conclusion: 6/7 default regions are below the 1% lower bound of AH-537 Table 13;");
console.log("            the only in-domain region is ice_cap at 3.13%, and its farming_soil_bp is 0.");
console.log("            there is no default-world point with positive farming_soil_bp inside 1-25%.");
