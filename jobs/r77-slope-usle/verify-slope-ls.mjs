// R77：用独立浮点实现复算 USLE LS，并与 worldctl info 的整数读数对照。
// 用法：node verify-slope-ls.mjs <info.json>
import fs from "node:fs";
import path from "node:path";

const root = "E:/GitHub/我的项目/WorldCreation-main";
const infoPath = process.argv[2] ?? path.join(root, "jobs/r77-slope-usle/info-seed1.json");
const referencePath = path.join(root, "jobs/r76-terrain/reference.json");
const info = JSON.parse(fs.readFileSync(infoPath, "utf8"));
const reference = JSON.parse(fs.readFileSync(referencePath, "utf8"));

const lengthFactor = Math.sqrt(100 / 22.13);
const maxLsBp = 30_000;

function lsBp(slopeBp) {
  const slope = Math.min(Math.max(slopeBp, 0), 10_000) / 10_000;
  const sin = slope / Math.sqrt(1 + slope * slope);
  const steepness = 65.41 * sin * sin + 4.56 * sin + 0.065;
  return Math.min(maxLsBp, Math.max(0, Math.round(lengthFactor * steepness * 10_000)));
}

let failures = 0;
let checked = 0;
for (const row of info.soil) {
  const expected = lsBp(row.slope_bp);
  const delta = Math.abs(expected - row.ls_bp);
  const ok = delta <= 1;
  if (!ok) failures += 1;
  checked += 1;
  console.log(`${ok ? "PASS" : "FAIL"} ${row.region} slope_bp=${row.slope_bp} ls_bp=${row.ls_bp} expected=${expected} delta=${delta}`);
}

for (const row of info.soil) {
  const penalty = Math.min(4_000, Math.floor(row.erosion_t_per_ha_x100 / 5));
  const expectedFertility = Math.floor(row.fertility_bp * (10_000 - penalty) / 10_000);
  const ok = expectedFertility === row.farming_soil_bp;
  if (!ok) failures += 1;
  console.log(`${ok ? "PASS" : "FAIL"} ${row.region} erosion=${row.erosion_t_per_ha_x100} farming_soil_bp=${row.farming_soil_bp} expected=${expectedFertility}`);
}

for (const profile of reference.profiles) {
  for (const band of ["lowland", "inland", "highland"]) {
    const slope = profile[`${band}_slope_bp`];
    if (!Number.isInteger(slope) || slope < 0) {
      failures += 1;
      console.log(`FAIL reference climate=${profile.climate_code} ${band} slope=${slope}`);
    }
  }
}

console.log(`RESULT ${failures === 0 ? "PASS" : "FAIL"} rows=${checked} reference_profiles=${reference.profiles.length} max_ls_bp=${maxLsBp}`);
process.exit(failures === 0 ? 0 : 1);
