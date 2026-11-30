// R56 六臂等价性读数：算法从全量过滤改为二分起点，六条 hash 应与 R55 逐位相同。
import { readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

const baseline = JSON.parse(readFileSync("tests/population/baseline.json", "utf8"));
const report = {};

for (const [name, arm] of Object.entries(baseline.arms)) {
  const stdout = execFileSync(
    "target/release/census.exe",
    [
      "--seed",
      String(baseline.world.seed),
      "--beings",
      String(baseline.world.beings),
      "--ticks",
      String(baseline.world.ticks),
      "--archetype",
      baseline.world.archetype,
      "--spawn",
      baseline.world.spawn,
      "--trade",
      arm.trade ? "on" : "off",
      "--movement",
      arm.movement ? "on" : "off",
      "--forage",
      arm.forage ? "on" : "off",
      "--nature",
      arm.nature ? "on" : "off",
    ],
    { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, shell: false },
  );
  const line = stdout.trim().split(/\r?\n/).filter((row) => row.startsWith("{")).pop();
  report[name] = JSON.parse(line);
  const expected = arm.state_hash.slice(0, 8);
  const actual = report[name].state_hash.slice(0, 8);
  console.log(
    name,
    report[name].alive,
    report[name].births,
    report[name].deaths,
    actual,
    expected === actual ? "same" : `MOVED(expected ${expected})`,
  );
}

writeFileSync(
  "jobs/r56-folded-window-index/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);
