// R76 参照数据自检：从 reference.json 的 375 个采样点重算 15 条剖面，
// 与写进 terrain.rs 的脉值逐字段对照。这个脚本不访问网络。
import fs from "node:fs";

const path = new URL("./reference.json", import.meta.url);
const reference = JSON.parse(fs.readFileSync(path, "utf8"));
const samples = reference.samples;
const expected = reference.profiles;
if (samples.length !== 375) throw new Error(`samples: expected 375, got ${samples.length}`);
if (expected.length !== 15) throw new Error(`profiles: expected 15, got ${expected.length}`);

const q = (sorted, p) => sorted[Math.floor(p * (sorted.length - 1))];
const median = (xs) => q([...xs].sort((a, b) => a - b), 0.5);
const round = (x) => Math.round(x * 10000) / 10000;

const actual = [];
for (let code = 0; code < 15; code += 1) {
  const pts = samples.filter((p) => p.code === code);
  if (pts.length !== 25) throw new Error(`code ${code}: expected 25 samples, got ${pts.length}`);
  if (pts.some((p) => p.elevation_m === null || !Number.isFinite(p.elevation_m))) {
    throw new Error(`code ${code}: null/NaN elevation`);
  }
  const elevations = pts.map((p) => p.elevation_m).sort((a, b) => a - b);
  const lowland = q(elevations, 0.1);
  const inland = q(elevations, 0.5);
  const highland = q(elevations, 0.9);
  if (!(lowland <= inland && inland <= highland)) {
    throw new Error(`code ${code}: elevations not monotone`);
  }
  const byLatLon = new Map(pts.map((p) => [`${p.lat},${p.lon}`, p.elevation_m]));
  const latSet = [...new Set(pts.map((p) => p.lat))];
  const lonSet = [...new Set(pts.map((p) => p.lon))];
  const slopeByElevation = [];
  const latM = 111_320;
  for (const p of pts) {
    if (p.lat === Math.max(...latSet) || p.lat === Math.min(...latSet)) continue;
    if (p.lon === Math.max(...lonSet) || p.lon === Math.min(...lonSet)) continue;
    const step = 0.125;
    const dzdx = (byLatLon.get(`${round(p.lat)},${round(p.lon + step)}`) - byLatLon.get(`${round(p.lat)},${round(p.lon - step)}`)) / (2 * step * latM * Math.cos((p.lat * Math.PI) / 180));
    const dzdy = (byLatLon.get(`${round(p.lat + step)},${round(p.lon)}`) - byLatLon.get(`${round(p.lat - step)},${round(p.lon)}`)) / (2 * step * latM);
    slopeByElevation.push({ e: p.elevation_m, slope_bp: Math.round(Math.hypot(dzdx, dzdy) * 10_000) });
  }
  slopeByElevation.sort((a, b) => a.e - b.e);
  const n = slopeByElevation.length;
  const lowSlopes = slopeByElevation.slice(0, Math.floor(n / 3)).map((x) => x.slope_bp);
  const highSlopes = slopeByElevation.slice(Math.ceil((2 * n) / 3)).map((x) => x.slope_bp);
  const midSlopes = slopeByElevation.slice(Math.floor(n / 3), Math.ceil((2 * n) / 3)).map((x) => x.slope_bp);
  actual.push({
    climate_code: code,
    city: pts[0].city,
    dataset: pts[0].dataset,
    sample_count: pts.length,
    lowland_elevation_m: lowland,
    inland_elevation_m: inland,
    highland_elevation_m: highland,
    relief_m: highland - lowland,
    lowland_slope_bp: median(lowSlopes),
    inland_slope_bp: median(midSlopes),
    highland_slope_bp: median(highSlopes),
    min_elevation_m: elevations[0],
    max_elevation_m: elevations[elevations.length - 1],
  });
}

for (let i = 0; i < 15; i += 1) {
  const got = actual[i];
  const want = expected[i];
  for (const key of Object.keys(want)) {
    if (got[key] !== want[key]) {
      throw new Error(`profile ${i} ${key}: expected ${want[key]}, got ${got[key]}`);
    }
  }
}
console.log(`PASS profiles=15 samples=375 empty=0 lowland<=inland<=highland=15/15`);
