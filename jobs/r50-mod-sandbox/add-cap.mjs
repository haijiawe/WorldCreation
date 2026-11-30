// 在 CAP-126 之后插入 CAP-127（R50），并把总数从 102 改成 103。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "06-feature-matrix.md");
const lines = readFileSync(path, "utf8").split("\n");

const cap126 = lines.findIndex((line) => line.startsWith("| CAP-126 |"));
if (cap126 === -1) throw new Error("找不到 CAP-126 行");

const row = [
  "| CAP-127 ",
  "内容包格式版本、能力清单与规则集编译：manifest 声明、1→2 迁移、严格冲突检测 ",
  "| **R50** | 部分 ",
  "| `crates/app-api/src/content/rules.rs`：`RuleOrigin{Builtin,PackRules,Ruleset(id)}`、`RuleLayer{origin,section}`、`FieldOrigin{field,origin}`、`CompiledRules{rules,origins,digest}`（`.overridden()` / `.origin_of(field)`）、`COVERED_FIELDS: [&str; 15]`、`compile_rules`（**复用** `materialise::world_rules_from_sections`，不写第二份搬运）、`compile_rules_strict`（两层不同值 → `RuleCompileError::Conflicting{field,first,first_value,second,second_value}`，相同值不算冲突，空层 → `Empty`）、`rules_digest`（每层 `origin.name()` 加整段 `RulesSection` 的 `Debug` 文本取 blake3 前 32 hex；不序列化 `WorldRules`）、`compile_pack` / `compile_pack_strict` / `PackCompilation{ruleset_ids,compiled}` / `CompilePackError{Unreadable,Conflict}`；`crates/app-api/src/content/migrate.rs`：`PACK_FORMAT_VERSION=2`、`FormatDeclaration{format_version,capabilities}`（`.needs_migration()` / `.allows()`）、`Capability{Content=0,Rules=1}`、`read_format`（**缺 `format_version` 读作 1、缺 `capabilities` 读作全授予**）、`read_capabilities`、`check_rules_capability`（声明了规则却没 `rules` 能力 → `CapabilityError::Refused`；判据是 material 的 `rules` 段非空**或** `rulesets` 非空）、`MIGRATIONS: [Migration; 1]`（1→2，`description=\"补齐 format_version 与 capabilities\"`）、`migrate_entries`（按链走；已最新时 `steps` 空、字节不变）、`MigrationError{ManifestMissing,ManifestNotJson,NoMigrationPath}`（版本比本 build 新就拒绝，不猜）、`summarise` / `content_hash_of` / `dataset_version_of` / `capabilities_text`；`crates/world-content/src/model.rs` 的 `Manifest` 追加 `format_version: Option<u32>` 与 `capabilities: Option<Vec<String>>`（都 `#[serde(default)]`）；`crates/app-api/src/content/store.rs` 的 `import_pack` 先迁移再校验能力，`read_pack_dir` / `write_pack_dir` 与导入导出共用 `read_tree` / `write_tree`；`tools/dev/worldctl/src/{cli.rs,commands.rs}` 的 `content --action inspect|migrate|rules`；`assets/content/manifest.json` 显式写 `format_version: 2` 与 `capabilities: [\"content\",\"rules\"]`（**`content_hash` 不变**：manifest 不在自己的覆盖范围里）。**沙箱语义**：能力只声明「这个包被允许声明哪类数据」，不授予代码执行、文件、网络，也不改世界；没有 WASM 或进程级沙箱、没有 mod 代码执行、没有运行时热加载、没有多包合并。证据：`cargo test -p app-api --lib content::` 63 passed（新增 18 条 rules/migrate 单测 + 2 条 import 集成测试）；真实入口 `jobs/r50-mod-sandbox/01-builtin-inspect.json`（内置包 format 2 / capabilities `content,rules` / 18 条 / 15 个登记文件 / `layers=[pack,standard,harsh]` / `overridden_fields=[hunger_per_tick_bp←harsh]` / `rules_digest=fe9869fb…`）、`03-v1-inspect.json`（删掉两个键的 v1 包读作 format 1 且 `needs_migration=true`，`content_hash` 与 `rules_digest` 与内置包逐位相同）、`04-v1-migrate.json`（from 1 → to 2、steps 一条、`content_hash` 不变）、`06-v1-migrate-again.json`（from 2 → 2、`steps=[]` 幂等）、`07-manifest-equivalence.json`（`content_hash` / `dataset_version` / 15 个文件摘要逐位相同；manifest 字节 2,928 因 `files` 元素 key 排序而不同）、`08-conflict-rules.json`（`hunger_per_tick_bp` 被 pack 写成 4321、被 harsh 写成 100 → exit 1）、`10-nocap-inspect.json`（`capability_ok=false`）、`11-unknown-capability-inspect.json`（未知能力 → `format_error=manifest-not-json`）；行为不变：28 人 seed 1 初始 `51f7f29c…` / 一年 `d21fb3d1…` / events 4,106 / treasury 1758 / 归档 6,212 条 572,669 字节 / replay `first_divergence=null` 与 R49 逐位相同。**缺口**：能力只是声明不是可执行沙箱；迁移只有 1→2 一步；manifest 会被迁移重排（内容身份不变但字节变）；`import_pack` 的迁移只在导入时发生，世界目录里已有的包不会自动升级；没有多包合并、没有签名或来源校验；`rules_digest` 只是同一构建里的身份，改字段顺序会换 digest，不是跨版本承诺 ",
  "|",
].join("");

lines.splice(cap126 + 1, 0, row);

const totalLine = lines.findIndex((line) => line.includes("R49 新增 `CAP-126` 后为 **102**"));
if (totalLine === -1) throw new Error("找不到总数那一行");
lines[totalLine] = lines[totalLine].replace(
  "R49 新增 `CAP-126` 后为 **102**",
  "R49 新增 `CAP-126` 后为 102，R50 新增 `CAP-127` 后为 **103**",
);

writeFileSync(path, lines.join("\n"), "utf8");
console.log(`inserted after line ${cap126 + 1}; total line ${totalLine + 1}`);
