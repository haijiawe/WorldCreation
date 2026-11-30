// R55 六臂重钉：只把窗口事实从活日志改为折叠历史。
//
// 预期只有 trade_off 的 state_hash 移动：它 1,000 tick 内归档 2,519 条事实，
// 旧代码的日死亡窗看不到归档里的死者；新代码读 `Narrative.history`，舆论因此不同。
// 其它五臂的合并事实没有落在窗口内的归档死亡上，哈希与 R52 逐位相同。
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
  console.log(
    name,
    report[name].alive,
    report[name].births,
    report[name].deaths,
    report[name].state_hash.slice(0, 8),
    `archived=${report[name].events_archived}`,
  );
}

writeFileSync(
  "jobs/r55-folded-window-facts/census-six-arms.json",
  JSON.stringify(report, null, 2) + "\n",
);

for (const [arm, measured] of Object.entries(report)) {
  const target = baseline.arms[arm];
  target.alive = measured.alive;
  target.births = measured.births;
  target.deaths = measured.deaths;
  target.deaths_by_location = measured.deaths_by_location;
  target.grain_by_location = measured.grain_by_location;
  target.transport = measured.transport;
  target.state_hash = measured.state_hash;
}

baseline.job = "r55-folded-window-facts";

const reasonMarker = "\n\nR55（2026-11-30，窗口事实改用折叠历史）";
const reasonSuffix =
  reasonMarker +
  "：`PolitySystem` 的年危机窗与 `OpinionSystem` 的日死亡窗/年传言窗不再只读 `Narrative.events`，" +
  "改读 `Narrative.folded_events_since`。census 每游戏日 prune 一次，trade_off 在 1,000 tick 内归档 " +
  "2,519 条事实，旧路径把归档里的死者当成零；新路径看见它们，所以只有 trade_off 的 `state_hash` " +
  "从 `5a20f502…` 移到 `e5729176…`。alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport " +
  "四项**与 R52 逐位相同**（746/0/254、988/0/12 六组复现）；其余五条 `state_hash` 也逐位未变。" +
  "没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";
if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR55 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 38 的 release build 上重测（原始读数在 " +
  "`jobs/r55-folded-window-facts/census-six-arms.json`），重钉脚本是 " +
  "`jobs/r55-folded-window-facts/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync("tests/population/baseline.json", JSON.stringify(baseline, null, 2) + "\n");
console.log("repinned", Object.keys(report).length, "arms");
