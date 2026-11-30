// README.md：设计基线一行补 R50，并改 144 格分布。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "README.md");
let text = readFileSync(path, "utf8");

function swap(before, after) {
  const count = text.split(before).length - 1;
  if (count !== 1) throw new Error(`锚点出现 ${count} 次：${before.slice(0, 60)}`);
  text = text.replace(before, after);
}

swap("R0–R49 已按批次推进", "R0–R50 已按批次推进");
swap("其余 D1 69 / D2 30 / N/A 44", "其余 D1 67 / D2 32 / N/A 44");

const r50 =
  "**R50（2026-11-30）** 把 `S6-E16`/`S7-E16` 从 D1 升到 D2，也就是把「外挂内容包能不能安全进这个仓」说清楚：" +
  "`crates/app-api/src/content/rules.rs` 把内置规则、包内 `rules` 与 `templates/rulesets.json` 的规则集编成一份 `CompiledRules`——" +
  "15 个受控字段（`ticks_per_day`/`days_per_year`/`hunger_per_tick_bp`/`eat_threshold_bp`/`satiation_bp`/`max_eat_grams`/" +
  "`default_tax_bp`/`repair_threshold_bp`/`repair_share_bp`/`breeding_residents`/`fertile_from_years`/`fertile_to_years`/" +
  "`wage_base_weight`/`skill_gain_per_day_bp`/`migration_pressure_bp`）各自带 `RuleOrigin{Builtin,PackRules,Ruleset(id)}`，" +
  "搬运只调 `materialise::world_rules_from_sections`（不写第二份），严格模式对「两层写了不同值」报 `Conflicting`，" +
  "`rules_digest` 是来源名 + 整段规则文本的 blake3 前 32 hex；`migrate.rs` 把包格式定到 2，`format_version` 缺省读作 1，" +
  "`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件），`Capability{Content,Rules}` 决定包能写什么——" +
  "声明了规则却没 `rules` 能力的包整包拒绝（内置包 `material.rules` 空但 `templates/rulesets.json` 有 2 套，所以内置包授 `content,rules`）。" +
  "`Manifest` 加 `format_version`/`capabilities` 两个可选字段，内置 `assets/content/manifest.json` 显式写到 2（`content_hash` 仍 `e8df3e69…`），" +
  "`import_pack` 先迁移再校验能力，`worldctl content --action inspect / migrate / rules` 三个动作进 CLI。" +
  "真实入口 11 份证据（内置包 format 2、v1 包迁移前后 `content_hash`/`rules_digest` 逐位相同、再迁幂等、冲突包 exit 1、只给 `content` 能力的包被拒）；" +
  "**世界一位没动**：28 人一年 `d21fb3d1…`、六臂六条 hash 与 R49 逐位相同、`just test-population` 205.6 秒 exit 0，全量 **207 段 / 4,067 passed**。" +
  "没有 WASM、没有 mod 代码执行、没有热加载、没有多包合并；能力是声明不是授权。";

const anchor = "（见 `jobs/r49-population-structure/`）。";
swap(anchor, anchor + r50);

writeFileSync(path, text, "utf8");
console.log("README.md updated");
