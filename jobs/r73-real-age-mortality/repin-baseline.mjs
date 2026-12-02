// R73 六臂重钉：默认自然死亡从 R18 的四柱命理寿元切回 UN WPP 2024 瑞士年龄别表。
//
// 这是**行为变化**：`AgingSystem::new()` 不再给每个 being 算 `lifespan_days` 并等寿元到点写
// `Fate`，而是对 1 岁及以上的人按年龄别年率折日抽 `Natural`；98 岁到期仍写 `OldAge`；0 岁仍由
// R29 的 `Infant` 通道负责。命理寿元保留为 `AgingSystem::with_fate_lifespan()` 显式构造器。
//
// 为什么六臂的人口计数会这样变：六臂只有 1,000 tick ≈ 42 个世界日。年龄别表在这 42 天里对
// 1,000 人的自然死亡期望不到 1 人，所以五个贸易臂从旧的 12 条 `Fate` 变成 0 死、全部 1,000
// 存活；`trade_off` 的 248 条仍是饥饿死亡（没有市场时冷区饿死），不是年龄别死亡。1,000 tick
// 本来就不该产生 R18 那 12 条寿元到点，这不是 aging bug。
//
// 读数来自 `jobs/r73-real-age-mortality/census-six-arms.json`（同一个 `census` 在 schema 38 的
// release build 上跑出来的），本脚本只把它们写回基线，band 一个字都不动。
import { readFileSync, writeFileSync } from "node:fs";

const path = "tests/population/baseline.json";
const baseline = JSON.parse(readFileSync(path, "utf8"));
const report = JSON.parse(
  readFileSync("jobs/r73-real-age-mortality/census-six-arms.json", "utf8"),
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

baseline.job = "r73-real-age-mortality";

const reasonMarker = "\n\nR73（2026-12-01，默认死亡路径改回真实年龄别表）";
const reasonSuffix =
  reasonMarker +
  "：`AgingSystem::new()` 的默认自然死亡从 R18 的四柱命理寿元改为 UN WPP 2024 瑞士 22 段年龄别表，" +
  "命理寿元保留为 `with_fate_lifespan()` 显式构造器。1 岁及以上按年率折日抽 `Natural`，" +
  "0 岁仍由 R29 的 `Infant` 通道负责，98 岁到期写 `OldAge`；`Fate` 只可能在命理构造器下出现。" +
  "六臂仍是 1,000 beings / 1,000 ticks（约 42 个世界日）：年龄别表在这 42 天里对 1,000 人的" +
  "自然死亡期望不到 1 人，所以旧基线里五个贸易臂各 12 条 `Fate` 全部消失、alive 从 988 回到" +
  " 1,000，`trade_off` 的 248 条是饥饿死亡而不是年龄别死亡。六条 `state_hash` 全换；" +
  "`grain_by_location` 与 transport 四项按同一次实测整体重钉，因为不再抽那 12 次 `Fate` 改变了" +
  " RNG 序列。没有一条 band 被放宽或收紧——只把锚点移到这次运行产生的位置。";

if (baseline.reason.includes(reasonMarker)) {
  baseline.reason =
    baseline.reason.slice(0, baseline.reason.indexOf(reasonMarker)) + reasonSuffix;
} else {
  baseline.reason += reasonSuffix;
}

const measuredMarker = "\nR73 的六臂由同一个";
const measuredSuffix =
  measuredMarker +
  " `census` 在 schema 38 的 release build 上重测（原始读数在 " +
  "`jobs/r73-real-age-mortality/census-six-arms.json`），重钉脚本是 " +
  "`jobs/r73-real-age-mortality/repin-baseline.mjs`。";
if (baseline.measured_from.includes(measuredMarker)) {
  baseline.measured_from =
    baseline.measured_from.slice(0, baseline.measured_from.indexOf(measuredMarker)) +
    measuredSuffix;
} else {
  baseline.measured_from += measuredSuffix;
}

writeFileSync(path, JSON.stringify(baseline, null, 2) + "\n");
console.log(`repinned ${Object.keys(report).length} arms`);
