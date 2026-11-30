// AGENTS.md §0：把 R50 补进当前阶段，并改基线数。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "AGENTS.md");
let text = readFileSync(path, "utf8");

function swap(before, after, expect = 1) {
  const count = text.split(before).length - 1;
  if (count !== expect) throw new Error(`锚点出现 ${count} 次（期望 ${expect}）：${before.slice(0, 50)}`);
  text = text.split(before).join(after);
}

swap("**207 段 / 4,047 passed / 9 ignored / 1 filtered**", "**207 段 / 4,067 passed / 9 ignored / 1 filtered**", 1);
swap("（2026-11-30 R49 后，`cargo test", "（2026-11-30 R50 后，`cargo test");
swap("144 格变为 **D1 69 / D2 30 / D3 1 / N/A 44**", "144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**");

const r50 =
  "R50（2026-11-30）把 `S6-E16`/`S7-E16` 升 D2，144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**" +
  "（世界层 A 类 8 格全部完成）：`crates/app-api/src/content/rules.rs` 给出 `CompiledRules`" +
  "（`RuleOrigin{Builtin,PackRules,Ruleset(id)}`、`FieldOrigin`、15 个 `COVERED_FIELDS` 的来源表、" +
  "`rules_digest`），`compile_rules` **只调** `materialise::world_rules_from_sections`（不写第二份搬运），" +
  "`compile_rules_strict` 对「两层写了不同值」报 `Conflicting{field,first,first_value,second,second_value}`；" +
  "`crates/app-api/src/content/migrate.rs` 给出 `PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、" +
  "`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件）、`Capability{Content,Rules}` 与 " +
  "`check_rules_capability`（声明了规则却没 `rules` 能力 → 整包拒绝）；`world_content::Manifest` 加 " +
  "`format_version`/`capabilities` 两个 `#[serde(default)]` 字段，`assets/content/manifest.json` 显式写到 2" +
  "（`content_hash` 仍 `e8df3e69…`），`import_pack` 先迁移再校验能力，`worldctl content --action inspect / migrate / rules`。" +
  "真实入口证据在 `jobs/r50-mod-sandbox/`（内置包 format 2、v1 包 format 1 且 `content_hash`/`rules_digest` 与内置包逐位相同、" +
  "迁移 1→2 后再迁幂等、冲突包 exit 1、只给 `content` 能力的包 `capability_ok=false`）；**不改世界**：" +
  "28 人一年 `d21fb3d1…`、六臂六条 hash 与 R49 逐位相同（`just test-population` 205.6 秒 exit 0）；" +
  "全量 **207 段 / 4,067 passed / 9 ignored / 1 filtered**。没有 WASM、没有 mod 代码执行、没有热加载、" +
  "没有多包合并；能力只是声明不是授权。";

const anchor = "全量 4,047 passed。";
if (!text.includes(anchor)) throw new Error("找不到 R49 段末尾");
text = text.replace(anchor, anchor + r50);

writeFileSync(path, text, "utf8");
console.log("AGENTS.md updated, length", text.length);
