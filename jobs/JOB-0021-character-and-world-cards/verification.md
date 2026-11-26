# JOB-0021-character-and-world-cards 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **CAP-079 = 部分** |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 身份与判定

- job_id：`JOB-0021-character-and-world-cards`
- 对应 contract：`jobs/JOB-0021-character-and-world-cards/contract.md`
- 施工主体：
  - `u-cards`：CAP-079 主体实现（`crates/app-api/src/export/cards/{mod,schema,artifact,ops,tests}.rs`，
    共 15087 / 26527 / 21932 / 21669 / 16953 字节）。**被运行时截断**，收尾消息停在「我现在要写集成测试
    `crates/app-api/tests/card_export.rs`」：集成测试、宿主接线、变异证明、交付文档四件事均未落盘。
  - `u-cards2`（本单元，接续）：写集成测试 12 条、接 5 条宿主 IPC、做 4 条真变异、写本文件与 contract。
    对 `u-cards` 的产物只做「修真实缺陷」与「补测试暴露的缺口」两类改动（见第 6 节 D3/D4/D5），
    不改卡片格式语义、不做风格重写。
- 完成时间：2026-11-17
- 判定：**CAP-079 = 部分**
  - 已完成：卡片 schema（v1）、创建、读取、导出、导入、世界卡导出/导入（库层）、幂等、篡改检测、
    schema 版本拒绝、跨世界迁移与告警、稳定原因码闭集、宿主 5 条 IPC。
  - 未完成：卡片 UI（`apps/studio/src/**` 一行未改）、卡片编辑/删除、资源引用字段、批量导出、
    世界卡导入的宿主 IPC、卡片路径安全分支的专属测试。逐条见第 7 节。

## 2. 交付物

| 路径 | 变更 | 归属单元 | 说明 |
|---|---|---|---|
| `crates/app-api/src/export/cards/mod.rs` | 修改（追加 3 个 re-export 名称） | u-cards 主体 + u-cards2 补 re-export | 冻结公开常量 `CREATED_BY_*` 原本在私有模块里，外部取不到 |
| `crates/app-api/src/export/cards/schema.rs` | 修改（仅 rustfmt） | u-cards / u-cards2 | 无语义改动 |
| `crates/app-api/src/export/cards/artifact.rs` | 修改（rustfmt + 1 处 let-chain 折叠） | u-cards / u-cards2 | 等价改写，为过 `clippy -D warnings` |
| `crates/app-api/src/export/cards/ops.rs` | 修改（rustfmt + 2 处 let-chain 折叠） | u-cards / u-cards2 | 同上 |
| `crates/app-api/src/export/cards/tests.rs` | 修改（仅 rustfmt） | u-cards / u-cards2 | 无语义改动 |
| `crates/app-api/src/export.rs` | 修改（`pub use cards::{…}` 追加 3 个名称） | u-cards2 | `CREATED_BY_AI` / `CREATED_BY_MANUAL` / `CREATED_BY_VALUES` |
| `crates/app-api/tests/card_export.rs` | **新增**（12 条集成测试，约 840 行） | u-cards2 | 只走公开 API，真写盘/真读回/真改字节，无文件系统 mock |
| `apps/studio/src-tauri/src/lib.rs` | 修改（+5 命令 +5 适配器 +2 测试，更新头部句子与 snake_case 断言） | u-cards2 | 薄适配器：`data_dir_for_command` → `lock_workspace` → `app_api::export::*` |
| `apps/studio/src-tauri/Cargo.lock` | cargo 自动更新（+131 / −5） | 非人工 | `app-api` 依赖边变化（`fate-engine`、`sha2` 传递依赖）导致 |
| `jobs/JOB-0021-character-and-world-cards/contract.md` | **新增** | u-cards2 | 契约 |
| `jobs/JOB-0021-character-and-world-cards/verification.md` | **新增** | u-cards2 | 本文件 |

未触碰（`git status --porcelain` 核对，且这些路径在本单元运行期间由其他并行单元持有）：
`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、`crates/world-ai/**`、
`crates/model-client/**`、`crates/agent-runtime/**`、`crates/mcp-client/**`、`crates/fate-engine/**`、
`crates/world-gen/**`、`crates/process-guard/**`、`apps/studio/src/**`（前端 TS）、`packages/contracts/**`、
`tools/**`、`tests/**`、`justfile`、`docs/**`、`assets/**`。

环境：Windows，`D:\WorldCreation`，私有 target `$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-cards2'`
（未用 `.tmp\target-main`）。宿主 `apps/studio/src-tauri` 是**独立 workspace**，`cd` 进去跑且**不**共享上面的 target。

## 3. 门禁表（原始结论行）

| 命令 | 退出码 | 原始结论 |
|---|---|---|
| `cargo check -p app-api` | 0 | `Finished \`dev\` profile` |
| `cargo test -p app-api --all-targets` | 0 | 13 个 target 全 `ok`，汇总 **passed=255 failed=0 ignored=1**（基线 243 passed / 12 target ⇒ **+12 条测试、+1 个 target**） |
| `cargo test -p app-api --test card_export` | 0 | `test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s` |
| `cargo clippy -p app-api --all-targets --all-features -- -D warnings` | 0 | `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 5.99s`，无 error/warning 行 |
| `cargo fmt -p app-api -- --check` | 0 | 无 `Diff in` 行 |
| `cd apps\studio\src-tauri; cargo test --all-targets` | 0 | lib target **passed=26 failed=0**（基线 24 ⇒ **+2**），bin target `0 passed` |
| `cd apps\studio\src-tauri; cargo clippy --all-targets --all-features -- -D warnings` | 0 | `Finished \`dev\` profile`，无 error/warning 行 |
| `cd apps\studio\src-tauri; cargo fmt -- --check` | 0 | 无 `Diff in` 行 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=416 violations=0` |

app-api 逐 target 原始行（顺序为 cargo 的目标字母序；总数 255）：

```text
test result: ok. 140 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.78s   ← lib（含 cards/tests.rs 的 crate 内单测）
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s     ← ai_isolation
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.51s    ← ai_pump
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.51s    ← **card_export（本单元新增）**
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.16s    ← diagnostics
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.17s    ← export_import_safety
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s     ← export_round_trip
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.19s     ← fate_chart_export
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s    ← narrative
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s     ← narrative_determinism
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s     ← narrative_real_model
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s    ← projection
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s    ← universe_map
```

宿主 lib target 原始行（26 条，新增 2 条已标注）：

```text
running 26 tests
...
test tests::card_command_refusals_keep_the_api_reason_and_one_studio_line ... ok          ← 新增
test tests::the_card_commands_stay_thin_adapters_over_the_app_api ... ok                  ← 新增
test tests::commands_with_multi_word_arguments_are_registered_under_snake_case_names ... ok  ← 已扩展 5 条名单
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

## 4. 行为覆盖（真实输出）

### 4.1 集成测试 `crates/app-api/tests/card_export.rs`（12/12 绿）

```text
running 12 tests
test the_card_refusals_are_stable_reason_codes ... ok
test creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest ... ok
test reading_a_stored_card_returns_its_document_and_its_binding ... ok
test a_card_does_not_move_the_world_schema_version ... ok
test creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone ... ok
test the_same_draft_in_two_worlds_yields_the_same_document_and_one_card_id ... ok
test exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes ... ok
test the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world ... ok
test a_manifest_whose_content_hash_does_not_bind_its_files_is_refused ... ok
test a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read ... ok
test a_hand_edited_card_document_is_refused_by_its_file_digest ... ok
test importing_a_card_from_another_world_copies_it_and_warns_about_the_origin ... ok

test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```

任务清单 12 项与测试的对应关系：

| # | 要求的行为 | 测试 | 断言方式（真实字节，非 mock） |
|---|---|---|---|
| 1 | 创建 → 目录树 + 正好两个文件 + 清单键恰好 7 个 + 无时间戳 | `creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest` | `file_names()` 排序后等于 `["card.json","manifest.json"]`；`manifest_keys()` 排序后等于 7 键；全文手工扫 `\d{4}-\d{2}-\d{2}`（无 regex 依赖）为零命中；`exported_at`/`exported_at_tick` 直接按键名断言不存在 |
| 2 | 同草稿两个世界 → `card.json` 逐字节相同、`card_id` 相同、清单因 `world_id` 不同而不同 | `the_same_draft_in_two_worlds_yields_the_same_document_and_one_card_id` | `sha256_hex` 相等 + 字节 `assert_eq!`；两份 `manifest.json` 的 `sha256` 不等且只差 `world_id`（断言两清单 `world_id` 分别等于两个世界 hex） |
| 3 | 同一世界重复创建幂等 | `creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone` | 第二次 `report.created == false`，两文件 `sha256` 与首次相等 |
| 4 | `get` 返回存下来的文档与绑定关系 | `reading_a_stored_card_returns_its_document_and_its_binding` | `view.card == 期望文档`；`report.card_id`/`world_id`/`directory` 指向实际目录；`being_bound` 与 `warnings` 一致 |
| 5 | 导出到临时目录 → 与规范目录逐字节相同 | `exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes` | 两目录 `card.json`/`manifest.json` 的 `sha256` 分别相等；再次导出同一目标 `created == false` |
| 6 | 跨世界导入 → 字节相同 + 「来自别的世界」告警 + 可重复幂等 | `importing_a_card_from_another_world_copies_it_and_warns_about_the_origin` | 导入后两文件 `sha256` 与源相等；`warnings == ["card-from-another-world"]`；再导一次 `created == false` |
| 7 | 改 `card.json` 一个字节 → 文件摘要不符 | `a_hand_edited_card_document_is_refused_by_its_file_digest` | 只改 `"description": "` 后的一个字符（长度不变、JSON 仍合法）→ `reason == "card-file-digest-mismatch"` |
| 8 | 改清单 `content_hash` → 清单不自洽 | `a_manifest_whose_content_hash_does_not_bind_its_files_is_refused` | 翻转 `content_hash` 首位十六进制字符 → `reason == "card-content-hash-mismatch"` |
| 9 | 未知 schema 版本 → 版本不支持**且先于文件摘要**判定 | `a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read` | 同时把 `schema_version` 改成 `2` **并**篡改一个载荷字节；只有版本检查先跑才会得到 `card-schema-version-unsupported`（第 5 节 M3 证明这条断言是有效的） |
| 10 | 世界卡：两次导出字节相同、清单无 tick/时间戳、跨世界导入被拒 | `the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world` | 两次导出两文件 `sha256` 相等；清单键恰好 7 个且无日期；`import_world_card` 到另一世界 → `reason == "card-world-mismatch"` |
| 11 | 错误码：世界不存在 / being 不存在 / 卡不存在 | `the_card_refusals_are_stable_reason_codes` | 分别断言 `world-not-found`、`being-not-found`、`card-not-found`，且每条都在 `CARD_REASONS` 闭集内、`code == "INVALID_ARGUMENT"` |
| 12 | 卡片没有升世界 schema | `a_card_does_not_move_the_world_schema_version` | `assert_eq!(app_api::SCHEMA_VERSION, 1)`；`CARD_SCHEMA_VERSION == 1`；`CARD_MANIFEST_SCHEMA_VERSION == 1`；`world_store::SUPPORTED_SCHEMA_VERSIONS == [5]`；建卡前后存档文件列表与 `paths.index()` 字节不变；建卡后 `SqliteSaveSink::open` 仍可打开 |

fixture 形态（与 `crates/app-api/tests/fate_chart_export.rs` 同构）：`Scratch` 临时目录（`Drop` 自删，
命名用 `std::process::id()` + 进程内 `AtomicU64` 计数器，**不用** `SystemTime::now()`）、`seed_world(data_dir, byte, tick)`
经 `WorldPaths` + `SqliteSaveSink` + `WorldSession::save()` 真落盘、`WorldPaths` 派生卡片目录。
篡改用 `serde_json` 重写清单并保持 pretty-print + 末尾换行，保证「只改一个字段」而不是重排整份文件。

### 4.2 宿主测试（2 条新增）

```text
test tests::the_card_commands_stay_thin_adapters_over_the_app_api ... ok
test tests::card_command_refusals_keep_the_api_reason_and_one_studio_line ... ok
```

- 前者对五条命令逐一断言三个接缝：`data_dir_for_command("<cmd>"`、`lock_workspace("<cmd>"`、
  `app_api::export::<cmd>(`，以及返回类型 `CharacterCardReport`/`CharacterCardView`/`WorldCardReport`；
  并用源码断言钉住两个非契约示例的参数形状（`world_id:String,source:String` 与
  `world_id:String,summary:Option<String>`）。这是编译期事实，运行时断言看不到，所以按仓库既有做法读
  `include_str!("lib.rs")`（先剥空白，`cargo fmt` 重排不会让测试说谎）。
- 后者对不存在的 `world_id` 调五个 `call_*` 适配器，逐一断言：`code == "INVALID_ARGUMENT"`、
  `correlation_id` 回传、`details.reason == "world-not-found"`、恰好一行
  `"<cmd> failed code=INVALID_ARGUMENT …correlation_id=…"`，并断言拒绝**没有**创建
  `<data_dir>/worlds/<world_id>`（不 panic、不 unwrap、无副作用）。

### 4.3 冻结的公开 API 可达性（编译期即可证明）

`crates/app-api/tests/card_export.rs` 顶层 `use app_api::export::{…}` 取用了：6 个函数、
`CharacterCard`/`CharacterCardDraft`/`CharacterCardReport`/`CharacterCardView`/`WorldCard`/`WorldCardReport`、
`CARD_SCHEMA_VERSION`、`CARD_MANIFEST_SCHEMA_VERSION`、`CHARACTER_CARD_KIND`、`WORLD_CARD_KIND`、`CARD_FILE`、
`CARD_REASONS`、`CARD_WARNINGS`、`WARNING_FROM_ANOTHER_WORLD`、`CREATED_BY_MANUAL`。
编译通过即证明它们仍是公开可达的（`CREATED_BY_*` 原本不可达，本单元补 re-export 后才编译过，见 D3）。

## 5. 变异表（4 条，全部真跑、真红、逐字节还原）

流程（每条都一样，防止链到过期 rlib 造成假红）：

1. 备份 `crates/app-api/src/export/cards/*.rs` 与 `export.rs` 到 `.tmp\cards2-backup\`（SHA-256 见 §5.5）；
2. 就地施加变异；
3. `cargo clean -p app-api`（强制重建，不依赖增量）后跑 `cargo test -p app-api --test card_export`；
4. 记录原始失败文本；
5. `Copy-Item` 备份回原位，重算 SHA-256 与备份逐一比对（`True` × 6）；
6. 还原后重跑全量门禁复绿（§3）。

| # | 变异 | 位置 | 红掉的测试 | 结果行 |
|---|---|---|---|---|
| M1 | 往清单塞 wall-clock 时间戳 `exported_at: "2026-11-17T04:09:00Z"` | `crates/app-api/src/export/cards/artifact.rs`：`CardManifest` 加第 8 个字段 + `new()` 初始化 | 「键恰好 7 个 / 无日期」2 条 | `10 passed; 2 failed` |
| M2 | 导入时跳过 `card.json` 摘要校验（`if false &&` 包住字节数与 sha256 两个比较） | `artifact.rs::read_verified`（两处比较） | 篡改检测 1 条 | `11 passed; 1 failed` |
| M3 | 把 `schema_version` 检查从 `validate` 移到 `read_verified` 的摘要校验**之后** | `artifact.rs::validate`（删除）+ `read_verified`（摘要后插入） | 未知版本 1 条 | `11 passed; 1 failed` |
| M4 | 幂等路径谎报「创建了」（`created` 写成常量 `true`） | `artifact.rs::publish`：`return Ok(false)` → `return Ok(true)` | 4 条（幂等/导出/导入/世界卡） | `8 passed; 4 failed` |

### 5.1 M1 — 清单塞时间戳

改动两行：结构体在 `content_hash` 后加 `pub exported_at: String`；`new()` 里在 `content_hash,` 后加
`exported_at: "2026-11-17T04:09:00Z".to_owned(),`。原始失败文本：

```text
---- creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest stdout ----

thread 'creating_a_character_card_writes_exactly_two_files_and_a_timestamp_free_manifest' (17756) panicked at crates\app-api\tests\card_export.rs:315:5:
assertion `left == right` failed
  left: ["card_id", "content_hash", "export_kind", "exported_at", "files", "generator_version", "schema_version", "world_id"]
 right: ["card_id", "content_hash", "export_kind", "files", "generator_version", "schema_version", "world_id"]

---- the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world stdout ----

thread 'the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world' (22848) panicked at crates\app-api\tests\card_export.rs:743:5:
assertion `left == right` failed
  left: ["card_id", "content_hash", "export_kind", "exported_at", "files", "generator_version", "schema_version", "world_id"]
 right: ["card_id", "content_hash", "export_kind", "files", "generator_version", "schema_version", "world_id"]

test result: FAILED. 10 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s
```

诚实说明：因为时间戳写的是**固定字符串**，测试 1/10 的「两次导出逐字节相同」那一半**没有**变红（仍然确定），
红的是「键恰好 7 个」那一半。若把时间戳换成真 `SystemTime::now()`，「两次导出相同」会一起红——但那会同时触发
boundary 的 nondeterministic-clock 红线，故此处用固定串，只证明「多一个字段就被抓」。

### 5.2 M2 — 导入时跳过载荷摘要校验

改动 `read_verified` 两处：`if false && payload.len() as u64 != record.bytes {` 与
`if false && digest != record.sha256 {`。原始失败文本：

```text
---- a_hand_edited_card_document_is_refused_by_its_file_digest stdout ----

thread 'a_hand_edited_card_document_is_refused_by_its_file_digest' (34176) panicked at crates\app-api\tests\card_export.rs:277:5:
assertion `left == right` failed: unexpected refusal: ApiError { code: InvalidArgument, message: "card_id ZTTL2SQCLUII74NNQAOZGBCG3ROJZMX2 is not the digest of this card's content (expected O5SE5QXUMX4LUMWXC4FKUVM2Z2HN62JS)", correlation_id: "c-tamper", details: Some(Object {"reason": String("card-id-mismatch")}) }
  left: Some("card-id-mismatch")
 right: Some("card-file-digest-mismatch")

test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.14s
```

**这条变异暴露的真实结构（值得后续保留）**：删掉载荷摘要校验后，篡改的 `card.json` 并不会被静默接受——
卡片 id 是内容寻址的，`CharacterCard::validate` 会因「文档重算出的 id ≠ 声明 id」以 `card-id-mismatch` 拒绝。
也就是说载荷摘要是**第二道**防线（第一道是内容寻址的 id）。测试断言的是**具体原因码**
`card-file-digest-mismatch`，所以它照样红：任何一层防线被拆都会被抓到，且报错不会串味。

### 5.3 M3 — 版本检查挪到摘要校验之后

改动两处：`CardManifest::validate` 里删掉 `schema_version` 检查（连同 10 行），在 `read_verified` 的
`reject_unknown_files(...)` 之前插入同一段检查（即**摘要比较之后**）。原始失败文本：

```text
---- a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read stdout ----

thread 'a_manifest_from_a_newer_schema_is_refused_before_the_file_digests_are_read' (24548) panicked at crates\app-api\tests\card_export.rs:277:5:
assertion `left == right` failed: unexpected refusal: ApiError { code: InvalidArgument, message: "\"card.json\" hashes to dc088ffde81ee1fd4fbe15889f682f208e80b5cb8de8cb37bc4fe2ed19a7f6c8 but manifest.json says 2a4eaa18ae964e8aa609a8fef4ba110d06c45ca8c62db34a342129dbcc387894", correlation_id: "c-version", details: Some(Object {"reason": String("card-file-digest-mismatch")}) }
  left: Some("card-file-digest-mismatch")
 right: Some("card-schema-version-unsupported")

test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```

这正是测试 9 的设计意图：它在同一个产物上**同时**放坏版本与坏字节，所以只有「版本检查先跑」才能得到
`card-schema-version-unsupported`。变异证明这条断言真的在约束顺序，而不是碰巧成立。

### 5.4 M4（可选第 4 条）— `created` 写成常量

改动一行：`artifact.rs::publish` 的幂等分支 `return Ok(false);` → `return Ok(true);`。原始失败文本：

```text
---- creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone stdout ----

thread 'creating_the_same_card_twice_is_idempotent_and_leaves_the_bytes_alone' (8636) panicked at crates\app-api\tests\card_export.rs:445:5:
the second create reports the artifact already existed

---- exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes stdout ----
thread 'exporting_a_card_to_a_chosen_directory_copies_the_canonical_bytes' (34756) panicked at crates\app-api\tests\card_export.rs:547:5:
assertion failed: !again.created

---- importing_a_card_from_another_world_copies_it_and_warns_about_the_origin stdout ----
thread 'importing_a_card_from_another_world_copies_it_and_warns_about_the_origin' (34420) panicked at crates\app-api\tests\card_export.rs:598:5:
assertion failed: !again.created

---- the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world stdout ----
thread 'the_world_card_is_byte_stable_and_cannot_be_imported_into_another_world' (30928) panicked at crates\app-api\tests\card_export.rs:737:5:
the world card already existed

test result: FAILED. 8 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s
```

### 5.5 还原校验（逐字节）

还原后 6 个文件的 SHA-256 与备份逐一比对，全部 `True`：

```text
artifact.rs True C8C984F02C83A07E75E96EC670A0A362795D80B18B62B594ED93F953F921C84B
export.rs   True ECAFB90EDCD7141DA3ED437FBEF77346366C972D04FFB2291F5F4002484775FA
mod.rs      True 77E43015E9367C5DA4D4D5404E2FA2CDA7FD743957CAEF00504BCC41A0920352
ops.rs      True 2A819BF28132EF4E0D31B09145FA568C6E0CEEE4FD80059A2D8D8E34B8AC56BE
schema.rs   True 9D8616C2CFFEBFA67F26728E6A38B17DF0B32BDE29AE6ACB0AAE4E6637C1377E
tests.rs    True F39F6938C87BD825F7CFB7276FB03D5FD6500EDC3E61BEDA80BEF6F2D35F5710
```

（这 6 个 SHA 是 **rustfmt 之后**的基线，也就是本单元最终交付状态；`u-cards` 被截断时的原始 SHA 因 D4 的
格式化而不同，逻辑内容未变。）还原后 `cargo clean -p app-api` + 全量测试复绿（§3）。

## 6. 偏差

| # | 偏差 | 原因 | 影响 |
|---|---|---|---|
| D1 | 宿主 `import_character_card` 的实际签名是 `(world_id, source)`，而任务清单写的是 `import_character_card(source)` | `app_api::export::import_character_card(data_dir, world_id_hex, source, cid)` 必须知道导入到**哪个世界**：卡是便携数据，「导入」的语义就是「把这张卡放进这个世界」；来源世界只体现在 `warnings`（`card-from-another-world`）里，不构成拒绝 | 命令名逐字不变；多一个必填参数。已由宿主测试钉住形状 |
| D2 | 宿主 `export_world_card` 的实际签名是 `(world_id, summary)`,而任务清单写的是 `export_world_card(world_id, destination)` | `app_api::export::export_world_card` **没有** `destination` 参数：世界卡的目录由解析后的 `world_id` 派生（`<data_dir>/worlds/<id>/cards/world-card/`），让宿主再复制一份会在宿主侧重写产物契约、并制造两个真源 | 命令名逐字不变；用 `summary: Option<String>` 取代 `destination`（`None` 时由 API 按 seed + generator_version 派生默认摘要） |
| D3 | 修改 `crates/app-api/src/export/cards/mod.rs` 与 `export.rs`，补 `CREATED_BY_MANUAL`/`CREATED_BY_AI`/`CREATED_BY_VALUES` 的 re-export | 契约把它们列为**冻结公开常量**，但 `u-cards` 只在私有模块 `cards::schema`（`mod schema;`）里 `pub const`，既没被 `cards/mod.rs` re-export，也没被 `export.rs` re-export，外部**无法取用**——冻结公开 API 不可达是真实缺陷 | 纯追加，不改任何既有条目；`app_api::export::CREATED_BY_MANUAL` 现在可用（集成测试已在用） |
| D4 | 对 `u-cards` 的 5 个卡片源文件跑了 `cargo fmt -p app-api` | 接续时 `cargo fmt -p app-api -- --check` 是红的（6 个文件，5 个是卡片的 + 我新写的测试），这是 `u-cards` 被截断时未跑的收尾门禁 | 仅空白/换行/参数换行变化，无语义改动；`cargo fmt --check` 现在 0 退出 |
| D5 | 把 4 处嵌套 `if` 折叠成 edition-2024 let-chain（`artifact.rs` 2 处、`ops.rs` 2 处） | `cargo clippy -p app-api --all-targets --all-features -- -D warnings` 报 4 × `clippy::collapsible_if`（`artifact.rs:344-357`、`ops.rs:56-68`、`ops.rs:135-149`），同样是 `u-cards` 未跑的收尾门禁 | 语义等价（`if a { if let b = c { … } }` → `if a && let b = c { … }`），同样只改了控制流写法；clippy 现在 0 诊断 |
| D6 | `apps/studio/src-tauri/Cargo.lock` 有 +131/−5 的自动改动 | `app-api` 的依赖（`fate-engine`、`sha2` 等）由**其他并行单元**加入，宿主的锁文件相对根 workspace 已过期；`cd apps\studio\src-tauri` 一编译就自动补齐 | 非人工编辑；不补齐则宿主编译不过 |
| D7 | 门禁曾出现过一次**与本 job 无关**的红：冷启动跑 `cargo clippy -p app-api --all-targets --all-features -- -D warnings` 时报 12 条 `clippy::result_large_err`，全部在 `crates/model-client/src/fetch.rs`（如 `:1286`、`:1318`，`Err` 变体 ≥136 字节） | `crates/model-client/src/fetch.rs` 当时是**另一个并行单元**的在写文件（`git status` 显示为未跟踪的新文件） | 属越界依赖的既有 lint，不在本单元写作用域；在依赖已被检查过之后，同一条命令 0 退出。记录在此以免被误读成本 job 失败 |
| D8 | `u-cards` 写入的 crate 内单测（`crates/app-api/src/export/cards/tests.rs`）本单元**未新增也未删除**，只被 rustfmt 重排 | 它已覆盖卡片模块的内部规则（清单哈希绑定、原因码词汇、报告字段等），本单元的职责是公开 API 的端到端与宿主接线，重复覆盖无收益 | 它计入 `-p app-api --lib` 的 140 条；本单元新增的是 12 条**集成**测试 + 2 条**宿主**测试 |

## 7. 未验证与风险

**能力缺口（CAP-079 仍未交付的部分，逐条）**

1. **卡片 UI 完全缺失**：`apps/studio/src/**`（`features/cards`、`characterCardStore.ts`、
   `worldCardStore.ts`）一行未改。桌面端没有任何按钮/面板能触发这 5 条 IPC，只能通过 IPC 或库调用。
   用户可见影响：CAP-079 在 GUI 上**不可用**。
2. **卡片编辑/删除未实现**：只有 create / get / export / import。卡片 id 内容寻址，「改卡」等于「生成新卡」，
   旧卡的保留/删除语义尚未定，属独立决策。
3. **资源引用未实现**：`docs/06-feature-matrix.md:198` 把「资源引用」列为 CAP-079 的最小验收之一，
   而 `CharacterCard`/`WorldCard` 没有任何立绘/头像/外部资源字段。补齐需升 `CARD_SCHEMA_VERSION` 到 2，
   并同步 `CARD_REASONS` 与清单校验（旧卡会被 `card-schema-version-unsupported` 明确拒绝，机制已就位）。
4. **批量导出未实现**：一次一张卡。
5. **世界卡导入没有宿主 IPC**：`app_api::export::import_world_card` 已实现且**拒绝跨世界**
   （`card-world-mismatch`，由集成测试 10 覆盖），但宿主只接了导出侧。补一条簿命令即可，本批未接。

**测试盲区（已实现但未被测试证明的部分，如实标注）**

6. **宿主成功路径未端到端**：宿主 crate 没有 `world-sim` 依赖（这是设计：宿主只是命令簿），因此宿主侧
   无法种子一个世界，2 条新测试全部断言**拒绝路径**。`create → get → export → import` 的成功路径只在
   `app-api` 层被证明（12 条集成测试），**没有**一条测试真的通过 Tauri IPC invoke 走通。
7. **`#[tauri::command]` 注册只做源码文本断言**，未在运行时启动 webview 调一次；`generate_handler!` 是否
   真的挂上这 5 条，靠的是 `include_str!("lib.rs")` 的文本断言（与既有 8 条命令同一套做法）。
8. **卡片路径安全分支无专属测试**：逃逸、软链/junction、大小写冲突、`too-large` 预算这些分支由
   `crates/app-api/src/export/paths.rs` 的既有单测与 `CARD_REASONS` 闭集覆盖，`card_export.rs` 没有为卡片
   单独构造这些坏输入（例如没有 `mklink /J` 指向卡片目录的用例）。
9. **并发/锁行为未测**：宿主的 `lock_workspace` 在 5 条新命令上生效，但没有「一边提交存档一边建卡」的并发用例。
10. **仅 Windows 实测**：路径大小写、junction、盘符相关的行为只在 Windows 上跑过。
11. **无性能基准**：只知单次操作 = 一次读存档 + 两个小 JSON 文件，未测时延/内存。
12. **`docs/06-feature-matrix.md` 的 CAP-079 行未更新**：`docs/**` 在本单元禁止写作用域内，
    该行仍写「角色卡与『世界卡』这类可编辑卡片未实现」。需要文档单元按本文件的判定同步（见第 8 节）。

**风险**

13. **`card_id` 内容寻址与「可变卡片」的心智模型冲突**：同一 draft 的第二次创建返回 `created=false`（幂等），
    改一个字符就是新卡、旧卡留在盘上。UI 切片必须先想清楚「列出全部卡片」与「改名/改描述」的交互，
    否则会出现用户以为在编辑、实际上在堆卡的情况。
14. **跨世界可移植性与世界归属的张力**：`card.json` 故意不含 `world_id`（可移植），`manifest.json` 含它
    （可追溯）。因此「同一张卡的产物在不同世界不完全逐字节相同」——差异只在清单，这是有意的，但下游若拿
    整目录做去重/同步，会看到两份不同的目录。
15. **世界卡的世界指纹只有三字段**（`world_id` + `seed` + `generator_version`）。若未来世界在**同 id 同 seed**
    下被重新生成（换了生成算法但没升 `generator_version`），旧世界卡仍会被判为「描述的是这个世界」。
    缓解依赖 `generator_version` 被如实升版，这属于生成侧的纪律，卡片侧无法自证。

## 8. 判定

- **CAP-079：部分**。
  - 库层（`app_api::export::cards`）与宿主 IPC 层**已交付**：schema v1、create/get/export/import（角色卡）、
    export/import（世界卡）、幂等、篡改检测、版本拒绝、跨世界迁移与告警、31 条稳定原因码、2 条警告码、
    5 条宿主命令。证据是 12 条真写盘集成测试 + 2 条宿主测试 + 4 条变异红灯。
  - **未交付**：卡片 UI、卡片编辑/删除、资源引用、批量导出、世界卡导入 IPC（第 7 节第 1–5 条）。
    其中「资源引用」是 `docs/06-feature-matrix.md:198` 明列的最小验收项，因此**不能**判为「完成」。
- 契约四件事全部落盘：① 集成测试 12 条（任务要求 ≥12 项行为，逐条对应见 §4.1）；
  ② 宿主 5 条命令 + 2 条测试 + 冻结断言更新；③ 4 条真变异（要求 ≥3）含原始失败文本与逐字节还原；
  ④ 两份文档（本文件 + `contract.md`）。
- 基线未下降：app-api **243 → 255** passed（+12，0 failed），target **12 → 13**；
  宿主 **24 → 26** passed（+2，0 failed）。
- `SchemaVersion` 未升：`assert_eq!(app_api::SCHEMA_VERSION, 1)` 与
  `assert_eq!(world_store::SUPPORTED_SCHEMA_VERSIONS, [5])` 由测试 12 实测钉住；未重生成
  `tests/kernel-vectors` / `tests/world-golden`。
- 越界依赖：`boundary-check: OK … violations=0`。
- 私有 target `.tmp\target-cards2` 与备份目录 `.tmp\cards2-backup` 已在收尾删除，释放 **3,078,807,552 字节
  （2.87 GiB）**（`.tmp\target-main` 全程未使用，宿主用其自身的 `apps/studio/src-tauri/target`）。

## 9. 结论

CAP-079 从「未实现」推进到「库层与宿主 IPC 层已完成、GUI 与编辑能力仍缺」，判定**部分**。卡片是
**确定性、可移植、可校验的旁路产物**：`card.json` 不含世界身份所以同一草稿跨世界逐字节相同，
`manifest.json` 恰好 7 个字段（无时间戳、无 tick、无 per-call 状态），载荷摘要 + 内容寻址 id 是两道独立防线，
schema 版本检查先于摘要读取。这三条性质不是文档承诺，而是 12 条集成测试 + 4 条变异红灯实测出来的。

后续按优先级：

1. **卡片 UI 切片**（解锁 CAP-079 的用户价值）：`apps/studio/src/**` 增加 `features/cards`，调 5 条 IPC；
   同时决定「列出/编辑/删除」的心智模型（第 7 节风险 13）。
2. **资源引用切片**：给卡片加资源引用字段 + 升 `CARD_SCHEMA_VERSION` → 2，补原因码与 UI；
   旧卡的拒绝路径已就位。
3. **世界卡导入 IPC**：`import_world_card` 已在库层实现且拒绝跨世界，宿主补一条簿命令 + 一条拒绝测试即可。
4. **文档同步**：`docs/06-feature-matrix.md:198` 的 CAP-079 行需要从「未实现」改为本文件的判定
   （`docs/**` 不在本单元写作用域）。
5. **补盲区**：宿主侧成功路径的端到端（需要给宿主加 `world-sim` 测试依赖，或在 `app-api` 侧加一条
   直接调用 `call_*` 的测试）、卡片路径安全分支的专属用例（junction/逃逸/预算）、并发提交与建卡的用例。