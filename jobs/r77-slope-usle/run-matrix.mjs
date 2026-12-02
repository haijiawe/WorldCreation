// R77 真实世界矩阵：8 个 28 人 + 8 个 1000 人世界，各 8,760 tick。
// 只调用 release worldctl，不读写世界内部文件。
import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const root = "E:/GitHub/我的项目/WorldCreation-main";
const worldctl = path.join(root, "target/release/worldctl.exe");
const outDir = path.join(root, "jobs/r77-slope-usle");
const tmpDir = path.join(root, ".tmp/r77");
fs.mkdirSync(tmpDir, { recursive: true });

const worlds = [];
for (let seed = 1; seed <= 8; seed += 1) {
  worlds.push({ arm: "small", seed, beings: 28, dir: path.join(tmpDir, `small-year-seed${seed}`) });
  worlds.push({ arm: "thousand", seed, beings: 1000, dir: path.join(tmpDir, `thousand-year-seed${seed}`) });
}

async function run(args) {
  const { stdout, stderr } = await execFileAsync(worldctl, args, {
    cwd: root,
    maxBuffer: 16 * 1024 * 1024,
    timeout: 20 * 60 * 1000,
  });
  return { stdout, stderr };
}

function lastJson(stdout) {
  const lines = stdout.trim().split(/\r?\n/).filter(Boolean);
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    try { return JSON.parse(lines[i]); } catch { /* keep looking */ }
  }
  throw new Error(`no JSON in stdout: ${stdout.slice(-500)}`);
}

function soilField(info, climate, field) {
  return info.soil.find((row) => row.climate_code === climate)?.[field] ?? null;
}

async function one(world, index) {
  const start = Date.now();
  fs.rmSync(world.dir, { recursive: true, force: true });
  await run(["new", "--world-dir", world.dir, "--seed", String(world.seed), "--archetype", "realistic_earth", "--beings", String(world.beings)]);
  const tick = lastJson((await run(["tick", "--world-dir", world.dir, "--ticks", "8760"])).stdout);
  const info = lastJson((await run(["info", "--world-dir", world.dir])).stdout);
  const row = {
    arm: world.arm,
    seed: world.seed,
    beings: world.beings,
    tick: info.tick,
    alive: info.alive_count,
    being_count: info.being_count,
    birth_records: info.birth_records,
    deaths: info.being_count - info.alive_count,
    events: info.event_count,
    mutations: tick.mutations,
    locations: info.location_count,
    regions: info.region_count,
    archive_records: info.archive_records,
    archive_bytes: info.archive_bytes,
    state_hash: info.state_hash,
    soil_continental_dry_slope_bp: soilField(info, 10, "slope_bp"),
    soil_continental_dry_ls_bp: soilField(info, 10, "ls_bp"),
    soil_continental_dry_farming_bp: soilField(info, 10, "farming_soil_bp"),
    soil_rainforest_ls_bp: soilField(info, 0, "ls_bp"),
    soil_rainforest_farming_bp: soilField(info, 0, "farming_soil_bp"),
    seconds: Math.round((Date.now() - start) / 100) / 10,
  };
  console.log(`[${index + 1}/${worlds.length}] ${world.arm} seed=${world.seed} alive=${row.alive} deaths=${row.deaths} hash=${row.state_hash.slice(0, 8)} soil=${row.soil_continental_dry_farming_bp} ${row.seconds}s`);
  return row;
}

const results = new Array(worlds.length);
let next = 0;
async function worker() {
  while (true) {
    const index = next;
    next += 1;
    if (index >= worlds.length) return;
    results[index] = await one(worlds[index], index);
  }
}
await Promise.all(Array.from({ length: 4 }, () => worker()));
fs.writeFileSync(path.join(outDir, "matrix.json"), JSON.stringify(results, null, 2) + "\n");
fs.writeFileSync(
  path.join(outDir, "worlds.csv"),
  "arm,seed,beings,tick,alive,being_count,birth_records,deaths,events,mutations,locations,regions,archive_records,archive_bytes,state_hash,soil_continental_dry_slope_bp,soil_continental_dry_ls_bp,soil_continental_dry_farming_bp,soil_rainforest_ls_bp,soil_rainforest_farming_bp,seconds\n" +
    results.map((r) => [r.arm, r.seed, r.beings, r.tick, r.alive, r.being_count, r.birth_records, r.deaths, r.events, r.mutations, r.locations, r.regions, r.archive_records, r.archive_bytes, r.state_hash, r.soil_continental_dry_slope_bp, r.soil_continental_dry_ls_bp, r.soil_continental_dry_farming_bp, r.soil_rainforest_ls_bp, r.soil_rainforest_farming_bp, r.seconds].join(",")).join("\n") + "\n",
);
console.log(`DONE ${results.length} worlds`);
