# R50 契约：内容包沙箱、规则集编译与版本迁移（S6-E16、S7-E16 升 D2）

## 1. 目标

`S6-E16`（区域/局地 · 创作/模组/编辑器）与 `S7-E16`（文明 · 创作/模组/编辑器）从 **D1 升 D2**。
144 格从 D1 69 / D2 30 / D3 1 / N/A 44 变为 **D1 67 / D2 32 / D3 1 / N/A 44**。

这两格现在的 gap 是同一句话：「无模组沙箱、规则集编译、版本迁移」。本批把这三件事各补一层，
并且**只补到能证明的程度**——不假装做出了 WASM 沙箱或热加载。

## 2. 现状盘点（开工前实测，不是推断）

| 已有 | 位置 | 说明 |
|---|---|---|
| 文件级沙箱 | `crates/app-api/src/content/store.rs` 的 `safe_relative` / `is_reserved_device_name` / `zip.rs`（只收 STORED） | 路径逃逸、设备名、symlink、zip 炸弹都拒；`an_entry_that_escapes_the_pack_directory_is_refused` 等 8 条测试守着 |
| 包完整性 | `crates/app-api/src/content/verify.rs` | manifest 摘要 + 逐文件摘要，编辑必须带对的 digest |
| 规则**校验** | `crates/world-content/src/pack.rs:878` `validate_rules_section` | 0 值、份额 0..=10000、闭区间、负金额，都有明确错误句 |
| 规则**搬运** | `crates/app-api/src/materialise.rs:780` `world_rules_from_sections` | **私有**，逐字段 `if let Some`，无中间产物、无来源、无冲突检测 |
| 版本**拒绝** | `crates/app-api/src/content/store.rs:330` `check_dataset_compatibility` | `dataset_version` 不等于内置就拒，并提示「重新导出」 |

**真缺的三件**：
1. **规则集编译没有产物**：搬完就丢，说不清「这个字段的值来自哪一层」，也检测不出「两层写了
   不同值、后一层静默赢」。
2. **版本只有拒绝、没有迁移**：`dataset_version` 不匹配时唯一出路是人工重导出。
3. **没有能力清单**：包能声明什么类别的数据（纯内容 / 规则覆盖）没有声明，也就无从校验。

## 3. 方案

### 3.1 规则集编译（`crates/app-api/src/content/rules.rs`，新建）

```text
RuleOrigin   = Builtin | PackRules | Ruleset(id)
RuleLayer    { origin: RuleOrigin, section: &RulesSection }
FieldOrigin  { field: &'static str, origin: RuleOrigin }
CompiledRules{ rules: WorldRules, origins: Vec<FieldOrigin>, digest: String }
```

- `compile_rules(layers: &[RuleLayer]) -> CompiledRules`：**复用** `world_rules_from_sections`
  做搬运（不重写第二份 `if let Some`），只在搬运前后记「哪个字段被哪一层写过」。因此
  `compile_rules(l).rules` 必须与 `world_rules_from_sections(sections)` **逐位相等**，
  这条由测试钉死。
- `compile_rules_strict(layers) -> Result<CompiledRules, RuleCompileError>`：两层对同一字段
  写了**不同的非 `None` 值**时返回 `Conflicting { field, first, second }`；相同的值不算冲突
  （多写一遍无害）。失败码 `RuleCompileError` 只有两个变体，`code()` 给封闭编号：
  `0 = conflicting`、`1 = empty`（一层都没有）。
- `digest`：`blake3(field=value\n…)` 的十六进制前 16 字节，字段按名字排序。**不**序列化
  `WorldRules`（它没有 serde），也不进快照——它只是「这套编译结果的身份证」。

### 3.2 版本迁移与能力清单（`crates/app-api/src/content/migrate.rs`，新建）

- `PACK_FORMAT_VERSION: u32 = 2`。`manifest.json` 的 `format_version` **缺省读作 1**——
  于是内置包一个字节都不改，`content_hash` 与所有 `state_hash` 不受影响。
- `Migration { from, to, description, apply: fn(&mut BTreeMap<String, Vec<u8>>) -> Result<(), MigrationError> }`，
  `MIGRATIONS: &[Migration]` 目前一条：**1 → 2**，做两件事——写 `"format_version": 2`、
  把 `"capabilities": ["content","rules"]` 显式补上（v1 包没有这两项）。
- `migrate_entries(entries) -> Result<MigrationReport, MigrationError>`：按链走，
  `MigrationReport { from, to, steps: Vec<&'static str>, entries }`。已是当前版本时
  `steps` 为空、`entries` 逐字节不变（幂等）。
- 失败：`NoMigrationPath { from }`（包版本比本 build 新）、`ManifestMissing`、`ManifestNotJson`。
- `Capability { Content = 0, Rules = 1 }`，`parse_capabilities(manifest)`：缺省 =
  两项都授予；出现未知字符串 → `UnknownCapability { name }`。
  **沙箱边界**：能力只决定「这个包被允许声明哪类数据」，不授予任何代码执行、文件、网络，
  也不改世界。这是 v1 的沙箱语义，写进 `docs/15` 的 gap。

### 3.3 入口（`tools/dev/worldctl`）

```text
worldctl content --action inspect --pack-dir <dir>
worldctl content --action migrate --pack-dir <dir> --out <dir>
worldctl content --action rules   --pack-dir <dir>
```

- `inspect`：`format_version` / `needs_migration` / `capabilities` / `layers` /
  `overridden_fields` / `rules_digest` / `content_hash` / `writes_rules` / `capability_ok`。
- `migrate`：迁移后写到 `--out`（不覆盖源），打印 `steps`、`content_hash` 与条目数。
- `rules`：严格编译，打印被覆盖的字段与来源；两层冲突时 exit `1`。

**与开工设计的偏差（可逆细节，实现时定）**：本仓 `Args::from_tokens` 不支持裸布尔开关
（每个 flag 必须带值），所以三个动作做成 `--action inspect|migrate|rules` 的三个值，
而不是三条子命令加 `--strict`；`rules` 恒为严格模式，宽松编译从 `inspect` 读。

### 3.4 接线（行为必须不变）

`materialise.rs` 的 `world_rules_from_sections` 保留（它是唯一搬运实现），`compile_rules`
调它。**不**改 `world_rules_from_sections` 的任何分支。

## 4. 允许改的路径

- 新增：`crates/app-api/src/content/rules.rs`、`crates/app-api/src/content/migrate.rs`、
  `jobs/r50-mod-sandbox/**`
- 修改：`crates/app-api/src/content/mod.rs`（`mod`/`pub use`/DTO）、
  `crates/app-api/src/content/store.rs`（`import_pack` 在版本不匹配时先尝试迁移）、
  `tools/dev/worldctl/src/{cli.rs,commands.rs}`、`docs/{06,13,14,15,16}`、`AGENTS.md`、
  `README.md`、`HANDOVER.md`
- 不动：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-content/**` 的既有行、
  内置内容包 `assets/packs/**`、`tests/**` 的既有断言

## 5. 明确不做

- 不做 WASM/进程级沙箱，不做 mod 代码执行（`docs/13` §9 与 `docs/08` 都不允许）。
- 不做运行时热加载：包的能力只在「新建世界 / 导入包」时生效，运行时改规仍走 R31 的
  `set_civil_law` 等命令。
- 不做多包合并（一次只有一个包），不做迁移的自动写回源目录（`migrate` 只写 `--out`）。
- 不改 `SchemaVersion`（仍 36）、不改 `WorldRules` 字段、不改 `state_hash` 算法。

## 6. 验收命令与判据

| 项 | 命令 | 判据 |
|---|---|---|
| 编译等价 | `cargo test -p app-api --lib content::rules` | `compile_rules(..).rules == world_rules_from_sections(..)` 逐字段通过 |
| 冲突检测 | 同上 | 两层不同值 → `Conflicting`，相同值 → 通过 |
| 迁移链 | `cargo test -p app-api --lib content::migrate` | v1→v2 后 `format_version=2`、能力补齐；再迁移幂等 |
| 缺步 | 同上 | `format_version=3` → `NoMigrationPath` |
| 能力 | 同上 | 未知能力 → `UnknownCapability` |
| 真实包 | `worldctl content inspect --pack-dir <内置包副本>` | `format_version=2`、`needs_migration=false`、`compiled_digest` 稳定两次相同 |
| 迁移真实包 | `worldctl content migrate` | 迁移后 `needs_migration=false`，`dataset_version` 与规则逐位不变 |
| 行为不变 | 28 人一年 | `d21fb3d1…` 与 R49 **逐位相同** |
| 六臂 | `just test-population` | exit 0，六条 hash 与计数与 R49 逐位相同 |
| 全量 | `cargo test --workspace …` | 207 段 / 新增 ≥14 passed，0 failed |

## 7. 回滚

本批不改 schema、不改内置包、不改世界行为。回滚 = 删两个新文件 + 还原三处
`mod`/`pub use`/CLI 分支 + `git checkout docs/`。没有数据迁移，没有快照不兼容。
