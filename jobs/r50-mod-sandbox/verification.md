# R50 验收：S6-E16、S7-E16 内容包格式、能力与规则集编译升 D2

## 1. 结论

`passed`（R50 范围）。`S6-E16` / `S7-E16` 从 D1 升 D2，144 格变为
**D1 67 / D2 32 / D3 1 / N/A 44**。

做成了什么：把「无模组沙箱、规则集编译、版本迁移」这句话拆成三件可验证的事。

1. **规则集编译有产物了**：`CompiledRules` 给出「每个字段最终由哪一层写下」与一个 `digest`。
   搬运仍然只有一份实现（`materialise::world_rules_from_sections`），编译只是围着它记来源。
   另有严格模式：两层对同一字段写了**不同的值**就报 `Conflicting`，并把两层与两个值都点名。
2. **版本有迁移了**：`manifest.json` 的 `format_version` 缺省读作 1，`MIGRATIONS` 有一条 1→2，
   只做加法（插 `format_version: 2` 与缺省 `capabilities`），已是最新时幂等；版本比本 build 新
   就 `NoMigrationPath`，不猜、不降级。
3. **有能力声明了**：`Capability::{Content,Rules}`。声明了规则却没 `rules` 能力的包在
   `import_pack` 里整包拒绝。能力只决定「这个包被允许声明哪类数据」，**不授予**代码执行、文件、
   网络，也不改世界——本仓没有 mod 代码执行这条路（`docs/13` §9、`docs/08`）。

没做成什么：没有 WASM 或进程级沙箱、没有 mod 代码执行、没有运行时热加载、没有多包合并、
没有签名或来源校验；迁移只有 1→2 一步；迁移会按 key 排序重写 manifest（内容身份不变，字节变）；
`rules_digest` 只是同一构建里的身份，改字段顺序会换 digest，不是跨版本承诺。六条都写进
`docs/15` 的 `gap` 与 §7。

## 2. 代码

| 文件 | 改动 |
|---|---|
| `crates/app-api/src/content/rules.rs`（新建） | `RuleOrigin{Builtin,PackRules,Ruleset(id)}`、`RuleLayer{origin,section}`、`FieldOrigin{field,origin}`、`CompiledRules{rules,origins,digest}`（`.overridden()` / `.origin_of(field)`）、`COVERED_FIELDS: [&str; 15]`、`field_text`、`compile_rules`（调 `world_rules_from_sections`）、`compile_rules_strict`、`rules_digest`、`PackCompilation{ruleset_ids,compiled}`、`CompilePackError{Unreadable,Conflict}`、`compile_pack` / `compile_pack_strict`。9 条单测 |
| `crates/app-api/src/content/migrate.rs`（新建） | `PACK_FORMAT_VERSION=2`、`FORMAT_VERSION_KEY` / `CAPABILITIES_KEY`、`Capability{Content=0,Rules=1}`（`name`/`from_name`/`ALL`）、`FormatDeclaration`（`.needs_migration()` / `.allows()`）、`CapabilityError{Unknown,Empty,Refused}`、`MigrationError{ManifestMissing,ManifestNotJson,NoMigrationPath}`（`code`/`name`/`message`/`Display`）、`MigrationReport{from,to,steps,entries}`、`Migration`、`MIGRATIONS`（一条 1→2）、`manifest_text`/`manifest_object`/`parse_listing` 复用、`read_format`、`migrate_v1_to_v2`、`migrate_entries`、`check_rules_capability`、`read_capabilities`、`dataset_version_of`、`content_hash_of`、`capabilities_text`、`summarise`。9 条单测 |
| `crates/world-content/src/model.rs` | `Manifest` 追加 `format_version: Option<u32>` 与 `capabilities: Option<Vec<String>>`，都 `#[serde(default)]`。**不加**这两个键的包逐字节行为不变 |
| `crates/app-api/src/content/store.rs` | `import_pack` 插两段：先 `migrate_entries` 迁移并重算目录逐文件摘要，再 `check_rules_capability`；新增 `read_pack_dir` / `write_pack_dir`（与导入导出共用 `read_tree` / `write_tree`，路径安全只有一份）；2 条集成测试：`an_old_format_pack_is_migrated_on_import`、`a_pack_that_declares_rules_without_the_rules_capability_is_refused` |
| `crates/app-api/src/content/mod.rs` | `mod migrate; mod rules;`、两批 `pub use`、`read_pack_dir` / `write_pack_dir`、两个新原因码 `pack-format-incompatible` / `pack-capability-refused` |
| `crates/app-api/src/materialise.rs` | `world_rules_from_sections` 由私有改 `pub(crate)` + 注释说明「搬运只有这一份，R50 的编译围着它记来源」 |
| `assets/content/manifest.json` | 插 5 行：`capabilities: ["content","rules"]` 与 `format_version: 2`，key 排序 + 2 空格 + 末尾换行保持。`content_hash` 仍 `e8df3e69…` |
| `tools/dev/worldctl/src/cli.rs` | `USAGE_TEXT` 加 `content`、`Command::Content{action,pack_dir,out_dir}`、`SUBCOMMANDS` 10→11、parse 分支校验三个 action、`migrate` 必须带 `--out`、其余不许带 |
| `tools/dev/worldctl/src/commands.rs` | `dispatch` 加分支；`content` / `content_entries` / `content_inspect` / `content_rules` / `content_migrate` / `overridden_wire` / `compile_detail` / `pack_path` |
| `jobs/r50-mod-sandbox/{run-evidence,run-world,update-grid,add-cap,fix-cap-row}.mjs` | 证据与收口脚本（Node，可重跑） |

**不动的**：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-content/**` 的既有行、
`SchemaVersion`（仍 36）、`WorldRules` 字段、`state_hash` 算法。

## 3. 单测（已实测）

```text
cargo test -p app-api --lib content::
test result: ok. 63 passed; 0 failed; 0 ignored; 279 filtered out
```

全量从 R49 的 4,047 涨到 **4,067**（+20：9 条 `rules.rs`、9 条 `migrate.rs`、2 条 `store.rs` 集成）。
段数仍是 207（没有新增测试二进制）。

| 文件 | 测试 | 钉住什么 |
|---|---|---|
| `rules.rs` | `compiled_rules_match_the_plain_overlay` | `compile_rules(l).rules` 与 `world_rules_from_sections(sections)` 逐位相等 |
| | `the_last_layer_owns_each_field` | 后一层赢，且 `origin_of` 指着后一层 |
| | `every_covered_field_is_listed_even_when_nobody_wrote_it` | 15 个字段全在 `origins` 里，没人写的来源是 `builtin` |
| | `every_covered_field_can_be_observed` | 15 个字段都能被 `overridden()` 看见（覆盖集与 `field_text` 不脱节） |
| | `strict_compilation_reports_a_conflict_that_plain_compilation_resolves` | 不同值 → `Conflicting{field,first,first_value,second,second_value}`；宽松编译取后者 |
| | `strict_compilation_accepts_the_same_value_twice` | 相同值重复写不算冲突 |
| | `an_empty_layer_list_is_an_error_only_in_strict_mode` | 空层：严格 `Empty`、宽松照常 |
| | `the_digest_is_stable_and_sensitive` | 同一输入两次同 digest；改一个值就变 |
| | `the_digest_separates_two_origins_with_the_same_values` | 值相同、来源不同 → digest 不同 |
| `migrate.rs` | `a_manifest_without_a_format_version_reads_as_version_one` | 缺键读作 1 |
| | `migrating_a_version_one_pack_writes_the_two_keys_and_keeps_everything_else` | 1→2 只插两个键，`content_hash`/`dataset_version`/`total_bytes` 不变 |
| | `migrating_twice_is_a_no_op` | 已是 2 时 `steps` 空且字节不变 |
| | `a_newer_format_is_refused_instead_of_being_downgraded` | 3 → `NoMigrationPath{from:3,supported:2}` |
| | `a_pack_without_a_manifest_or_with_bad_json_is_named` | `ManifestMissing` / `ManifestNotJson` |
| | `unknown_or_empty_capabilities_are_refused` | 未知能力名 → `Unknown`；空数组 → `Empty` |
| | `a_manifest_without_capabilities_grants_both` | 缺键 = 全授予 |
| | `a_pack_that_declares_rules_needs_the_rules_capability` | 声明规则 + 无 `rules` 能力 → `Refused` |
| | `the_embedded_pack_is_already_at_the_current_format` | 内置 manifest 是 2 且有 `content,rules`（防止有人把它改回去） |
| `store.rs` | `an_old_format_pack_is_migrated_on_import` | 导入 v1 包后，磁盘上是 2 且 `capabilities` 齐 |
| | `a_pack_that_declares_rules_without_the_rules_capability_is_refused` | 导入被拒，目录不存在（整包拒绝，不留半个包） |

`cargo test -p worldctl`：4 passed（含 `every_golden_world_agrees_with_worldctl`）。

全量门禁（`test-all-final.txt`）：

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
suites=207 passed=4067 failed=0 ignored=9 filtered=1
```

`^test result: FAILED` 与 `^failures:` 都是 0 行。

## 4. 六臂重钉（已实测）

`just test-population`：**205.6 s wall，exit 0**（`test-population.txt`）。

六条 `state_hash` 与 R49 **逐位相同**，计数一条没变：

| 臂 | alive / births / deaths | `state_hash` |
|---|---|---|
| `trade_off` | 746 / 0 / 254 | `28d909ae2af21fabae98bd615eaad34afa894b1c8888dcb6809c8664fefec6da` |
| `trade_on` | 988 / 0 / 12 | `13ab5416a8c20d28bc32d73ddf4382d2ed1af94373dafd1cc33b9c01a0173146` |
| `movement_on` | 988 / 0 / 12 | `5a27f120c96b22eb9962e79815a70388298896f4523c751d8cfa4a7b0d56f264` |
| `world_live` | 988 / 0 / 12 | `3e34e82252a17b36f24f5f75549a95c3a4841be4c8761059cfe6858280997ad5` |
| `forage_only` | 988 / 0 / 12 | `ac9abdc192b5640aa3da986c56cc2a4c56825288cff81fc366c6640b53512677` |
| `nature_live` | 988 / 0 / 12 | `27cd35d3acb39d5391454607c7fdd45ec7d8c51528cf2cf1df678a57b59cdc30` |

逐地点死亡、`transport` 四项（`trade_on` 36150/32399/3751/789 等）、settlement 份额、
`the_market_only_arms_still_produce_their_recorded_hashes` 与
`no_band_is_wider_than_the_claim_it_guards` 全部按原值通过，**band 宽度一条未改**。
这正是本批要的结论：内容包的格式声明与规则集编译不进世界。

`just test-population` 这次 205.6 秒，其中 42.35 秒是重编（`app-api` 被改过，六臂的
`population-baseline` 依赖它）。R49 的 238.5 秒是另一次运行的读数，两者不必相等。

## 5. 真实世界（已实测）

`jobs/r50-mod-sandbox/run-world.mjs`，28 人 seed 1，`realistic_earth`：

| 项 | 值 | 与 R49 |
|---|---|---|
| 初始 `state_hash` | `51f7f29c6b63502962d0b777514a92985e8de959a456eee3925e56dad5d84323` | 相同 |
| 一年（8,760 tick）`state_hash` | `d21fb3d11b268aa2c04b8f736f9c003c4c8b4408e47508126724e6295755fd51` | 相同 |
| `event_count` | 4,106 | 相同 |
| `treasury` | 1,758 | 相同 |
| `archive_records` / `archive_bytes` | 6,212 / 572,669 | 相同 |
| `alive_count` / `being_count` | 28 / 28 | 相同 |
| replay（`--to 8760`） | `first_divergence=null`，`ticks_compared=8760` | 相同 |

一年耗时 25.0 秒（`run-world.mjs` 全程 59.5 秒含 new + tick + info + replay）。

判据写在 `24-world-checks.json`，七项全 `true`，`all_pass: true`。

## 6. 真实入口（已实测）

`worldctl content`，全部走真实目录与真实 `manifest.json`（证据在 `jobs/r50-mod-sandbox/`）：

| 文件 | 命令 | 结果 |
|---|---|---|
| `01-builtin-inspect.json` | `content --action inspect --pack-dir assets/content` | format **2**、capabilities `content,rules`、`needs_migration=false`、18 条、15 个登记文件、`layers=[pack,standard,harsh]`、`overridden_fields=[hunger_per_tick_bp←harsh]`、`rules_digest=fe9869fb71d838dd8dc26c1ff2da4563`、`content_hash=e8df3e69…`、`writes_rules=true`、`capability_ok=true` |
| `02-builtin-rules.json` | `content --action rules --pack-dir assets/content` | 严格编译通过，exit 0 |
| `03-v1-inspect.json` | 把 `format_version` 与 `capabilities` 删掉的副本 | format **1**、`needs_migration=true`、`content_hash` 与 `rules_digest` 与内置包**逐位相同** |
| `04-v1-migrate.json` | `content --action migrate --pack-dir .tmp/r50-pack-v1 --out .tmp/r50-pack-v1-out` | `from=1`、`to=2`、`steps=["补齐 format_version 与 capabilities"]`、18 条、`content_hash` 不变 |
| `05-v1-migrated-inspect.json` | 对迁移结果 inspect | format 2、`needs_migration=false`，其余与 v1 逐位相同 |
| `06-v1-migrate-again.json` | 对结果再迁一次 | `from=2`、`to=2`、`steps=[]`（幂等） |
| `07-manifest-equivalence.json` | 迁移结果 vs 内置 manifest | `content_hash` / `dataset_version` / 15 个文件摘要逐位相同；字节 2,928 vs 2,928 但 `bytes_identical=false`（`files` 元素 key 排序） |
| `08-conflict-rules.json` | 冲突包（material 写 4321、harsh 写 100） | **exit 1**，stderr：`hunger_per_tick_bp 被 pack 写成 4321，又被 harsh 写成 100` |
| `09-conflict-inspect.json` | 同一冲突包走宽松编译 | exit 0，后一层（harsh=100）赢 |
| `10-nocap-inspect.json` | 只给 `content` 能力的包 | `capability_ok=false`、`writes_rules=true` |
| `11-unknown-capability-inspect.json` | `capabilities: ["content","sandbox"]` | `format_error=manifest-not-json`、`capability_ok=null` |

## 7. 偏差（必须读）

1. **入口写法与开工契约不同**：契约 §3.3 原写三条子命令加 `--strict`；本仓 `Args::from_tokens`
   不支持裸布尔开关（每个 flag 必须带值），所以做成 `content --action inspect|migrate|rules`，
   `rules` 恒严格、宽松编译从 `inspect` 读。契约 §3.3 已按实现改写并注明是可逆细节。
2. **迁移会重排 manifest 的字节**：`serde_json` 的 `Map` 是有序 `BTreeMap`，迁移重写时按 key 排序，
   `files` 数组元素里的 `path`/`sha256`/`bytes` 也随之统一顺序。**内容身份不变**
   （`content_hash` 与被覆盖文件逐位相同，`07` 证明），但「迁移后与手写的内置 manifest 逐字节
   相同」不成立，也不该成立。
3. **内置包必须显式写到 2**：`format_version` 缺省读作 1，若内置包不写这一项，`inspect` 会永远报
   「需要迁移」——那不是真的。所以 `assets/content/manifest.json` 加了 5 行；因为
   `content_hash` 不覆盖 manifest 自己，`content_hash`、`dataset_version`、所有 `state_hash` 都没变。
4. **`rules_digest` 用 `Debug` 文本而不是序列化**：`WorldRules` 没有 serde，给它补 serde 会多一条
   「快照格式」的边，本批不该碰。代价是改字段顺序会换 digest——这是对的，那份编译结果确实变了。
5. **`CompilePackError::code()` 的 `Conflict` 是 `1 + RuleCompileError::code()`**（0=pack 读不出来、
   1=冲突、2=空层）。这是**新**的封闭编号，不进世界、不进快照，只进命令行的诊断。

## 8. 未验证

- 没有跑 Studio/Tauri 的内容包面板：R50 只加 `worldctl` 入口，`app_api` 的两个 DTO/函数没有被
  Tauri 命令调用，Studio 也没有新面板。**UI 路径未验证**，也不在本批范围内。
- 没有测 1000 人档：R50 不碰世界代码，28 人一年与 R49 逐位相同已经足够证明行为不变；
  1000 人档的 hash 在 R49 记录里保留，未在 R50 复跑。
- 没有测真实用户包的历史兼容：只在「内置包副本删两个键」这一种 v1 形态上验过迁移。
  真实世界里可能还有别的 v1 包形态（例如没有 `capabilities` 但有别的键），它们走同一条 `read_format`。

## 9. 剩余风险

- **能力没有强制力**：`capabilities` 只在 `import_pack` 时校验，世界里已有的包不会被复查；
  也没有签名，作者可以随便声明。
- **迁移是单向加法**：只支持 1→2。将来 2→3 需要新 `Migration`，`MIGRATIONS` 的链式应用已具备
  （`migrate_entries` 按链走），但没有回滚（`--out` 是副本，源目录不动，这算兜底）。
- **manifest 重排会打断人眼 diff**：作者如果手工维护 manifest，迁移一次之后 `git diff` 会很大。
  这是可接受的（manifest 本来就由工具生成），但要知道。
- **`COVERED_FIELDS` 只有 15 个**：`RulesSection` 里还有别的字段，编译不会报它们的来源，
  严格模式也不会检它们的冲突。这是刻意的范围（15 个主要旋钮），但要写清楚。

## 10. 复现

```powershell
$env:PATH = "C:\Windows\System32;C:\Program Files\Git\cmd;%USERPROFILE%\.cargo\bin;$env:PATH"
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"; $env:TEMP = $env:TMP

cargo build --release -p worldctl --bins
cargo test -p app-api --lib content::
node jobs/r50-mod-sandbox/run-evidence.mjs
node jobs/r50-mod-sandbox/run-world.mjs
node jobs/r50-mod-sandbox/update-grid.mjs

$just = "%USERPROFILE%\AppData\Local\Microsoft\WinGet\Packages\Casey.Just_Microsoft.Winget.Source_8wekyb3d8bbwe\just.exe"
& $just test-population
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- `
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
```

回滚 = 删两个新文件 + 还原 `mod`/`pub use`/CLI 分支 + `git checkout assets/content/manifest.json docs/`。
没有数据迁移，没有快照不兼容。
