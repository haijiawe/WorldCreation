// R50 的行为不变证据：内容包格式与规则集编译都不进世界，28 人 seed 1 一年必须与 R49 逐位相同。
//
// 判据来自 jobs/r49-population-structure/verification.md：
//   初始 51f7f29c… / 一年 d21fb3d1… / replay first_divergence=null
//   一年 events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节

import { execFileSync } from "node:child_process";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const repo = process.cwd();
const out = join(repo, "jobs", "r50-mod-sandbox");
const world = join(repo, ".tmp", "r50-world28");
const worldctl = join(repo, "target", "release", "worldctl.exe");

/** 跑一条 worldctl，返回 { exit, lines, stdout, stderr }。 */
function run(args) {
  try {
    const stdout = execFileSync(worldctl, args, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      maxBuffer: 64 * 1024 * 1024,
    });
    return { exit: 0, stdout: stdout.trim(), stderr: "" };
  } catch (error) {
    return {
      exit: error.status ?? -1,
      stdout: (error.stdout ?? "").toString().trim(),
      stderr: (error.stderr ?? "").toString().trim(),
    };
  }
}

/** 进度行之外的最后一条 JSON 就是结果。 */
function lastJson(result) {
  const lines = result.stdout.split(/\r?\n/).filter((line) => line.startsWith("{"));
  return lines.length > 0 ? JSON.parse(lines[lines.length - 1]) : null;
}

function record(name, payload) {
  writeFileSync(join(out, name), JSON.stringify(payload, null, 2) + "\n", "utf8");
  console.log(`${name}: ${JSON.stringify(payload).slice(0, 200)}`);
}

if (existsSync(world)) rmSync(world, { recursive: true, force: true });

const created = run(["new", "--world-dir", world, "--seed", "1", "--archetype", "realistic_earth", "--beings", "28"]);
const initial = lastJson(created);
record("20-world-initial.json", { exit: created.exit, state_hash: initial?.state_hash, tick: initial?.tick });

const ticked = run(["tick", "--world-dir", world, "--ticks", "8760"]);
const year = lastJson(ticked);
record("21-world-year1.json", {
  exit: ticked.exit,
  state_hash: year?.state_hash,
  tick: year?.tick,
  generation: year?.generation,
});

const info = run(["info", "--world-dir", world]);
const infoJson = lastJson(info);
record("22-world-info.json", { exit: info.exit, ...infoJson });

const replayed = run(["replay", "--world-dir", world, "--to", "8760"]);
const replayJson = lastJson(replayed);
record("23-world-replay.json", { exit: replayed.exit, ...replayJson, stderr: replayed.stderr });

const expected = {
  initial_hash: "51f7f29c6b63502962d0b777514a92985e8de959a456eee3925e56dad5d84323",
  year_hash: "d21fb3d11b268aa2c04b8f736f9c003c4c8b4408e47508126724e6295755fd51",
  events: "4106",
  treasury: "1758",
  archive_records: "6212",
  archive_bytes: "572669",
};
const checks = {
  initial_matches_r49: initial?.state_hash === expected.initial_hash,
  year_matches_r49: year?.state_hash === expected.year_hash,
  events_match_r49: String(infoJson?.event_count) === expected.events,
  treasury_matches_r49: String(infoJson?.treasury) === expected.treasury,
  archive_records_match_r49: String(infoJson?.archive_records) === expected.archive_records,
  archive_bytes_match_r49: String(infoJson?.archive_bytes) === expected.archive_bytes,
  replay_first_divergence_null: replayJson?.first_divergence === null,
};
record("24-world-checks.json", { expected, checks, all_pass: Object.values(checks).every(Boolean) });
