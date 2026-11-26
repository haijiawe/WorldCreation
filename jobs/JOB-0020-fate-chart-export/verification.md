# JOB-0020-fate-chart-export 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（CAP-097 判定 **部分**） |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

- 状态：completed（CAP-097 判定 **部分**，见第 6/7 节）
- 完成时间：2026-11-17
- 对应 contract：`jobs/JOB-0020-fate-chart-export/contract.md`
- 结论：`app_api::export_fate_chart` 已能按 `(world_id, being_id)` 从世界最新已提交存档算出命盘，落成独立目录 `<data_dir>/worlds/<world_id>/exports/fate-<being>/`，内含全字段 `chart.json`（2270–2273 B）与逐文件 sha256 的 `manifest.json`（455 B）；独立跑两次导出，两个文件的 sha256 完全一致；8 种路径逃逸、软链/junction、非目录、外来占用、超预算、未知世界、未知 being、死者各有稳定原因码并被测试钉住；宿主新增第 9 条 IPC `export_fate_chart`。**未做**：UI、批量导出、命盘导入、时区/地理、`五行局`/`命宫` 字段（`FateChart` 冻结类型里没有）、历表向量。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `D:\WorldCreation\crates\app-api\src\export\fate.rs` | 新增（约 1200 行，含 21 条测试） | CAP-097 主体：导出流程、代理出生输入、命盘清单、原因码闭集 |
| `D:\WorldCreation\crates\app-api\tests\fate_chart_export.rs` | 新增（5 条集成测试） | 只走公开 API 的端到端验证：真实存档 → 真实导出 → 磁盘字节断言 |
| `D:\WorldCreation\crates\app-api\src\export.rs` | 追加 `mod fate;` 与 `pub use fate::{…}` | 暴露新入口；`fate` 作为 `export` 子模块以复用其私有写入器/路径规则，不放宽任何可见性 |
| `D:\WorldCreation\crates\app-api\src\lib.rs` | 追加 re-export | 与既有 `ExportReport`/`export_world` 同风格，从 crate 根可取 |
| `D:\WorldCreation\crates\app-api\src\test_support.rs` | 抽出 `seed_world_with(..., populate)`；`seed_world` 改为委托 | `WorldState::default()` 没有 being，导出测试需要种一个 being；既有 `seed_world` 语义不变 |
| `D:\WorldCreation\crates\app-api\Cargo.toml` | 追加 `fate-engine = { path = "../fate-engine" }` | 导出是派生视图，必须现场算盘；`docs/dependency-rules.json:399` 已允许该边 |
| `D:\WorldCreation\crates\fate-engine\src\lib.rs` | 追加 `ENGINE_VERSION`、`CHART_SCHEMA_VERSION`、`civil_year_days` | 清单要记录真实引擎版本/schema 版本（不在 app-api 另定义一份）；闰年规则由引擎提供，app-api 不重写 |
| `D:\WorldCreation\apps\studio\src-tauri\src\lib.rs` | 追加第 9 条 IPC `export_fate_chart` + 适配器 + 1 条宿主测试；更新冻结的 snake_case 断言 | 宿主接线；错误继续走既有 wire 映射（`ApiError`/`ErrorCode`/`details.reason`） |
| `D:\WorldCreation\apps\studio\src-tauri\Cargo.lock` | cargo 自动更新（+128/−5） | `app-api → fate-engine` 新依赖边导致（新增 `block-buffer` 等 sha2 传递依赖） |
| `D:\WorldCreation\jobs\JOB-0020-fate-chart-export\contract.md` | 新增 | 本 job 契约 |
| `D:\WorldCreation\jobs\JOB-0020-fate-chart-export\verification.md` | 新增 | 本文件 |

未触碰（按契约禁碰并已用 `git status` 核对）：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、`crates/world-ai/**`、`crates/model-client/**`、`crates/process-guard/**`、`crates/agent-runtime/**`、`crates/world-gen/**`、`tools/**`、`tests/**`、`justfile`、`docs/**`、`assets/**`、`apps/studio/src/**`（前端 TS 一行未改）。

## 3. 实测证据

环境：Windows，Rust workspace `D:\WorldCreation`，`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-fateexp'`（私有 target，未用 `.tmp\target-main`，未碰他人 target）。

### 3.1 门禁（原始结论行）

| 命令/入口 | 退出码或结果 | 关键输出 |
|---|---|---|
| `cargo test -p app-api --all-targets` | 0 | 12 个 target 全 `ok`；汇总 **passed=222 failed=0 ignored=1**（基线 196 passed / 1 ignored ⇒ 本 job +26：21 单测 + 5 集成） |
| `cargo test -p fate-engine --all-targets` | 0 | **passed=88 failed=0 ignored=0**（与基线 88 相同，本 job 未改动其行为） |
| `cd apps\studio\src-tauri; cargo test -p studio-host --all-targets` | 0 | **passed=24 failed=0**（基线 23 ⇒ +1 条宿主任原因码测试） |
| `cargo clippy -p app-api -p fate-engine --all-targets --all-features -- -D warnings` | 0 | 无 error/warning 行 |
| `cargo fmt -p app-api -p fate-engine -- --check` | 0 | 无 `Diff in` 行 |
| `cargo clippy -p studio-host --all-targets -- -D warnings`（契约外附加） | 0 | 无 error/warning 行 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=47 npm_edges=0 files_scanned=392 violations=0` |

app-api 逐 target（原始行）：

```text
test result: ok. 119 passed; 0 failed; 0 ignored
test result: ok. 2 passed; 0 failed; 0 ignored
test result: ok. 12 passed; 0 failed; 0 ignored
test result: ok. 12 passed; 0 failed; 0 ignored
test result: ok. 11 passed; 0 failed; 0 ignored
test result: ok. 8 passed; 0 failed; 0 ignored
test result: ok. 5 passed; 0 failed; 0 ignored      ← 新增 tests/fate_chart_export.rs
test result: ok. 10 passed; 0 failed; 0 ignored
test result: ok. 3 passed; 0 failed; 0 ignored
test result: ok. 0 passed; 0 failed; 1 ignored
test result: ok. 19 passed; 0 failed; 0 ignored
test result: ok. 21 passed; 0 failed; 0 ignored     ← 新增 export::fate（18 tests + 3 vocabulary_tests）
```

### 3.2 命盘导出目录树的真实样子

真实跑一次（`WCE_FATE_EXPORT_DIR` 证据入口），`Get-ChildItem -Recurse` 原始输出（世界 `5a5a…5a`，being `AEAAAAAAAAAAAAAAAAAAAAAAAH`）：

```text
DIR  \worlds
DIR  \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a
DIR  \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\exports
DIR  \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\snapshots
FILE \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\world.sqlite  32768 bytes
DIR  \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\exports\fate-AEAAAAAAAAAAAAAAAAAAAAAAAH
FILE \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\exports\fate-AEAAAAAAAAAAAAAAAAAAAAAAAH\chart.json  2270 bytes
FILE \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\exports\fate-AEAAAAAAAAAAAAAAAAAAAAAAAH\manifest.json  455 bytes
DIR  \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\snapshots\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a
FILE \worlds\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\snapshots\5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a\ef0dd2fa8da3e786503662aae9651d48fa24459f1d09f067403f3d8ab1d71304.wcsnap  226 bytes
```

`manifest.json` 实例（**完整原文**，注意没有任何时间戳/tick 字段）：

```json
{
  "schema_version": 1,
  "export_kind": "chart",
  "generator_version": "0.1.0",
  "chart_schema_version": 1,
  "world_id": "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
  "being_id": "AEAAAAAAAAAAAAAAAAAAAAAAAH",
  "content_hash": "4cd275b7dd28596e430b921cf8164eee32e2e18cc9ef166f18821d915eca4981",
  "files": [
    {
      "path": "chart.json",
      "sha256": "fd66fb29fb24f2e3783cba8238d45affd763d5fa32cf47cd53ed18f9f77ccb94",
      "bytes": 2270
    }
  ]
}
```

`chart.json` 真的带全字段（`Get-Content` 截取，完整文件 2270 B）：`input`（world_id / local{year,day_of_year,hour,minute,second,is_epoch_boundary} / clock{day_length_ticks,ticks_per_hour,days_per_year,epoch_name:"fate-proxy-solar",epoch_start_tick,time_zone_offset_ticks} / longitude_east_milli:0 / latitude_north_milli:0）、`bazi`（year/month/day/hour_pillar 各含 stem+branch，`element_counts`）、`ziwei`（12 个 `palaces`，每个含 index/name/stars，如 `{"index":4,"name":"财帛","stars":["太阴"]}`，`{"index":5,"name":"疾厄","stars":["廉贞","天府"]}`，`{"index":6,"name":"迁移","stars":[]}`，`{"index":9,"name":"田宅","stars":["紫微"]}`，`{"index":11,"name":"父母","stars":["七杀"]}`；`body_palace: 6`）。

### 3.3 两次导出字节相同的证据（两对 sha256）

同一次运行内导出两次（`exporting_twice_produces_byte_identical_artifacts`，原始输出两行）：

```text
first  chart.json sha256=ef444bff17801c2c0e15a812ead95914bbe5e6c538c8d335d2399b853c93ddf9 manifest.json sha256=36ef44afc13a3892c9168d654c22abdf92b0e2bb57f246f2a052bd058c0281af content_hash=32b370721b77029ba38dc1c6f4ded25dee6c3aae6c15065dd8c7577714c28f6a
second chart.json sha256=ef444bff17801c2c0e15a812ead95914bbe5e6c538c8d335d2399b853c93ddf9 manifest.json sha256=36ef44afc13a3892c9168d654c22abdf92b0e2bb57f246f2a052bd058c0281af content_hash=32b370721b77029ba38dc1c6f4ded25dee6c3aae6c15065dd8c7577714c28f6a
```

另做一次**跨进程、跨数据目录**的独立复核（两个全新 temp 数据目录各跑一次导出，PowerShell `Get-FileHash` 原始输出）：

```text
=== export A ===
FD66FB29FB24F2E3783CBA8238D45AFFD763D5FA32CF47CD53ED18F9F77CCB94   (chart.json)
7463982B6A88B642D3C8955BAE8666AEEC8349673F2D84B623811016DD35A3C4   (manifest.json)
=== export B ===
FD66FB29FB24F2E3783CBA8238D45AFFD763D5FA32CF47CD53ED18F9F77CCB94   (chart.json)
7463982B6A88B642D3C8955BAE8666AEEC8349673F2D84B623811016DD35A3C4   (manifest.json)
=== byte compare ===
chart.json equal: True
manifest.json equal: True
```

### 3.4 路径逃逸测试的原始通过行（8 种，超出要求的 4 种）

`cargo test -p app-api --lib export::fate::tests::path_escape -- --nocapture`：

```text
escape ".." refused: code=INVALID_ARGUMENT reason=path-escape
escape "../../../etc" refused: code=INVALID_ARGUMENT reason=path-escape
escape "C:\\Windows\\System32" refused: code=INVALID_ARGUMENT reason=path-escape
escape "\\\\server\\share\\fate" refused: code=INVALID_ARGUMENT reason=path-escape
escape "D:\\evil" refused: code=INVALID_ARGUMENT reason=path-escape
escape "fate-../../etc" refused: code=INVALID_ARGUMENT reason=path-escape
escape "/absolute/etc" refused: code=INVALID_ARGUMENT reason=path-escape
escape "....//....//etc" refused: code=INVALID_ARGUMENT reason=path-escape
test export::fate::tests::path_escape_attempts_are_refused_with_the_frozen_reason ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 118 filtered out
```

该测试同时断言：8 次尝试之后 `<world>/exports` 目录**不存在**（没有任何东西被创建在 exports 根或其外），且同级 `worlds/` 下没有多出目录。

Junction（软链类）真实通过行——**本机可建 junction，不是 `UNAVAILABLE` 早退**：

```text
test export::fate::tests::a_junction_at_the_exports_root_cannot_redirect_the_export ... junction exports root refused: code=INVALID_ARGUMENT reason=symlink
```

### 3.5 其余原因码的原始通过行

```text
test export::fate::tests::a_dead_being_is_refused ... dead being refused: code=INVALID_ARGUMENT reason=being-not-alive message=being AEAAAAAAAAAAAAAAAAAAAAAAAD of world 66666666666666666666666666666666 is dead; a chart is cast for the living
test export::fate::tests::a_tampered_artifact_fails_its_own_verification ... tampered artifact refused: code=INTERNAL message=the written chart ...\chart.json is not the bytes this export computed
test export::fate::tests::an_exports_root_that_is_a_file_is_refused ... ok            (reason=not-a-directory)
test export::fate::tests::an_oversized_chart_is_refused_by_the_budget ... ok          (reason=too-large)
test export::fate::tests::an_unknown_world_is_refused ... ok                          (reason=world-not-found)
test export::fate::tests::a_world_id_that_is_not_a_world_id_is_refused_as_world_not_found ... ok
test export::fate::tests::an_unknown_being_is_refused ... ok                          (reason=being-not-found)
test export::fate::tests::a_destination_occupied_by_a_foreign_artifact_is_refused ... ok (reason=destination-not-writable)
test export::fate::tests::a_manifest_that_lies_about_its_files_is_refused ... ok      (INTERNAL)
test export::fate::tests::re_exporting_over_a_complete_artifact_is_an_idempotent_no_op ... ok
test export::fate::tests::the_chart_does_not_change_when_the_world_ticks ... ok
test export::fate::tests::a_lowercase_being_id_lands_in_the_same_canonical_directory ... ok
test export::fate::tests::the_proxy_birth_respects_the_world_year_length_and_is_stable ... ok
test export::fate::tests::artifact ... files=1 chart_bytes=2271 manifest_bytes=455      (the_written_artifact_names_every_field_fate_engine_computed)
```

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-097 导出路径存在（库入口） | 通过 | `app_api::export_fate_chart` 落盘 `chart.json` + `manifest.json`（§3.2 树） |
| CAP-097 导出路径存在（宿主 IPC） | 通过（注册与拒绝路径） | 第 9 条命令进 `generate_handler!`；冻结测试 `commands_with_multi_word_arguments_are_registered_under_snake_case_names` 通过；`export_fate_chart_refusals_keep_the_api_reason_and_one_studio_line` 通过 |
| CAP-097 全字段不丢 | 通过 | `the_written_artifact_names_every_field_fate_engine_computed` 断言 input/bazi（四柱+element_counts）/ziwei（12 宫+主星+body_palace）全部在场 |
| CAP-097 幂等与确定性 | 通过 | §3.3 两对 sha256；`re_exporting…is_an_idempotent_no_op`（`created=false`）；`two_exports_are_byte_identical_and_ignore_the_world_tick`（manifest 也相同） |
| CAP-097 路径安全（复用 CAP-093） | 通过 | §3.4 八种逃逸 + junction + 非目录；`vocabulary_tests::the_path_reasons_are_the_cap_093_words_not_new_ones` 证明复用的是 CAP-093 的同一批词，未新造 |
| CAP-097 错误码闭集 | 通过 | §3.5 九码；`vocabulary_tests::the_reason_set_is_closed_and_kebab_case` 钉住 `FATE_EXPORT_REASONS` 的元素与 kebab 形状 |
| CAP-073 命盘计算 | 未改（只消费） | `cargo test -p fate-engine --all-targets` 仍 88 passed |
| CAP-093 世界导出未回归 | 通过 | app-api 全量 222 passed 含原 `.wcexport` 全部测试 |
| 宿主 wire 形状未变 | 通过 | `ErrorCode` 十变体冻结测试仍通过（未新增变体）；宿主测试断言 `details["reason"]` |
| 前端 UI | **未实现** | `apps/studio/src/**` 一行未改；`git status --porcelain apps/studio/src` 为空 |

## 5. 确定性和恢复

- Golden/hash：`chart.json` sha256 `ef444bff…c93ddf9`（world `33…33`）/ `fd66fb29…7ccb94`（world `5a…5a`）；`manifest.json` sha256 `36ef44af…c0281af` / `7463982b…35a3c4`；`content_hash` `32b37072…4c28f6a` / `4cd275b7…ca4981`。两次导出逐字节相同（§3.3）。
- 回放：不适用——命盘不进存档，导出只读最新已提交存档；等价回放由「同输入两次导出字节相同」覆盖。
- 存档 round-trip：不适用（未改任何存档格式；`SchemaVersion` 未升）。
- 故障注入：
  - 篡改 `chart.json` → 自校验拒绝，`INTERNAL`，消息点名文件（§3.5）。
  - 篡改清单 `files[0].bytes` → 拒绝，`INTERNAL`，消息给出「清单内容摘要 X 不绑定它自己的 files[]（Y）」。
  - 目标已存在**不同**产物 → 拒绝且**保留**外来产物字节（测试断言 tampered 文件仍在、未被覆盖）。
  - `exports` 被普通文件占用 → `not-a-directory`。
  - `exports` 是 junction → `symlink`。
  - 注入 `Budget{max_file_bytes:8, max_total_bytes:8}` → `too-large`，且不留半个产物目录。
- 未覆盖的边界：见第 7 节（UI、批量、导入、时区、地理、`五行局`/`命宫`、历表向量、非 24 小时制的世界时钟、`case-collision` 不可达）。

## 6. 偏差

- 与 contract 的范围偏差：**无**（owned paths 内，无越界写入）。实施中有 3 处对设计的**收敛**，记录如下：
  1. `export_fate_chart` 的签名去掉了 `app_version` 参数。原因：把宿主 app 版本写进产物会让「app 升级后重新导出同一命盘字节不同」，直接违反本 job 的确定性不变量。清单里记录 `fate_engine::ENGINE_VERSION`（可复现所需的是**算盘引擎**版本，不是壳版本）。影响：宿主适配器少传一个参数；报告/清单语义更正确。
  2. `五行局` 与 `命宫` 支序**没有导出**（不是遗漏，是冻结类型里不存在）。证据：`crates/fate-engine/src/ziwei.rs:162` `let (_, bureau) = five_element_bureau(year_stem, destiny_num);` —— `bureau` 被丢弃；`ziwei_from_lunar`（同文件 :153）构造 `ZiweiChart { palaces, body_palace }`（:193-196），既无 `five_element_bureau` 也无 `life_palace_branch`，`palaces[0].index` 恒为 0 使 `destiny_num` 不可恢复。补救路径（需另开切片，且必须升 `CHART_SCHEMA_VERSION`）：在 `ziwei.rs:162` 保留 `bureau`，在 `crates/fate-engine/src/chart.rs` 的 `ZiweiChart` 增加 `five_element_bureau: u8` 与 `life_palace_branch: u8` 两个字段，然后 `export_fate_chart` 原样导出即可。未在本 job 做的原因：会改冻结类型、需重跑 88 条 fate-engine 测试，且当时 `crates/fate-engine/src/lib.rs` 正被另一并行切片修改（`git status` 显示 `M`）。
  3. 「being 的出生输入」采用确定性**代理**，不是真实出生记录：`Being`（`crates/world-sim/src/state.rs:599`）没有出生字段，世界也没有经纬度（全仓 grep 无 geography）。代理输入写进 `chart.json` 的 `input` 块并且 `epoch_name = "fate-proxy-solar"`、经纬度 0、时区 0，便于调用方识别。影响：命盘是「世界中该 being 的稳定命盘」，不是天文学意义上按真实出生地/出生时刻的盘。
- 为什么：见每条的「原因」。
- 对架构/依赖/数据格式的影响：新增一条 `app-api → fate-engine` 依赖边（rules 文件已允许，`boundary-check violations=0` 证明未违规）；新增旁路产物格式 `fate` 清单 v1；`WorldState`/`SchemaVersion`/快照格式**零影响**。
- 谁批准：本单元为 `lead` 委派的实现单元，上述 3 处收敛均属实现层对不变量的必要服从（1、3）或对冻结契约的明确不做（2），已在报告中如实上报，由 `lead` 决定是否另开切片。

## 7. 未验证与风险

- 未运行项及原因：
  - **UI/E2E**：`apps/studio/src/**` 不在本切片写作用域（任务硬约束），因此没有「点按钮 → 出文件」的端到端截图。宿主侧只验证了命令注册与拒绝路径。
  - **批量导出**：未实现，也未测。
  - **命盘导入**：未实现。
  - **时区 / 真太阳时 / 地理经纬度**：世界数据无地理，未实现（代理值 0）。
  - **历表向量**：未引入外部星历，未做星历对照。
  - **非 24 小时制的世界时钟**：世界 `clock` 若是 `hours_per_day != 24` 或 `days_per_year ∉ {365,366}`，`fate-engine` 本身会返回 `NotImplemented`；此时导出返回 `INTERNAL`。未写专门测试（属引擎侧能力边界，不在本 job 范围）。
  - **`case-collision`**：单文件产物（只有 `chart.json`）下不可达，只作为闭集成员与 CAP-093 词汇一致性存在；未构造多文件冲突测试。
- 推断项：`chart.json` 里的 12 宫/主星内容正确性依赖 `fate-engine`（本 job 只保证「不丢字段」，不重新验证紫微/八字算法）。`fate-engine` 88 条测试全绿是其正确性证据，不是我新增的证据。
- 已知风险：
  1. 代理出生输入可能被下游误读为真实历法（缓解：`input` 块显式写 `fate-proxy-solar`、经纬度 0、时区 0；本文档与契约均标注「代理」）。
  2. 产物目录被外来内容占用时拒绝覆盖（`destination-not-writable`），调用方需先手工删除；这是有意的安全取舍，但对「反复调试」略不友好。
  3. 并行切片会短暂改坏共享 crate（实测遇到 `crates/world-sim/src/systems/cognition_system.rs` 被另一切片改到编译失败，`error[E0432]: unresolved import cognition_system::CognitionSystem`），导致宿主门禁短时红；本单元没有「修」别人的代码，等其修好后重跑（约 20 s 后恢复）。
- 下一 job 必须处理的问题：UI 入口；`ZiweiChart` 补 2 字段并升 `CHART_SCHEMA_VERSION`；批量导出与命盘导入的命名/冲突契约；地理字段（若要真实时区）。

## 8. 安全与性能

- 权限/工具/路径：无新增权限；所有写入固定在 `<data_dir>/worlds/<world_id>/exports/` 之内，canonical 检查 + 逐组件 symlink 拒绝（复用 CAP-093 `paths::*`）。目录名只由解析后的 `EntityId` 生成（`fate-<26 base32>`），调用方字符串永不进路径——`vocabulary_tests::the_artifact_name_is_built_from_the_parsed_id` 钉住。
- 敏感数据：无。`chart.json` 只含世界 id、being id（规范 base32）、代理出生参数与命盘；不含 PII、不含绝对路径（`directory` 在**报告**里，不在产物里）。注意：报告 `directory` 字段是绝对路径，与 `.wcexport` 的 `ExportReport.directory` 行为一致。
- 性能是否达到 contract 目标：contract 未定性能指标；实测单次导出 = 1 次存档读 + 1 次 `compute_chart` + 写两个小文件（2270 B + 455 B），整套 21 条 fate 单测 0.14–0.23 s 内跑完。
- 若未达到：不适用。预算上限沿用 CAP-093（512 MiB / 2 GiB），超限 `too-large`。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（库入口 + 宿主 IPC + 原因码闭集 + 产物格式均已实测）。但 UI 切片必须知道「命盘盘面缺 `五行局`/`命宫` 支序」这一事实，否则会显示成缺失字段。
- 标记 completed 的依据：六条门禁全绿（§3.1）、21+5 条新测试全绿、5 条变异各自实跑出红灯并已回滚（§10）、产物真实落盘且有两次独立导出字节相同的证据（§3.2/§3.3）。
- 回滚点：删除 `crates/app-api/src/export/fate.rs`、`crates/app-api/tests/fate_chart_export.rs` 与 4 处追加（`export.rs`、`lib.rs`、`Cargo.toml`、宿主 `lib.rs` 的命令+handler+测试断言）；磁盘上删除 `exports/fate-*` 即可（无状态影响）。
- 需要重新评估的 ADR/未决事项：无新 ADR。若要把 `五行局`/`命宫` 纳入 `FateChart`，需先决策「冻结类型能否在 1.x 内增字段」——这属 ADR 级决定，不在本 job。

## 10. 变异证明

全部 5 条变异都实跑出红灯，已回滚，回滚后门禁复绿（§3.1）。M1 是任务要求的「偷偷塞时间戳」那条。

### M1 — 往清单里塞 wall-clock 时间戳（必须让「两次导出字节相同」护栏变红）

改动（`crates/app-api/src/export/fate.rs`）：`FateManifest` 增加字段 `exported_at: String`，构造时 `exported_at: format!("{:?}", std::time::SystemTime::now())`。

原始失败文本（`cargo test -p app-api --lib export::fate::tests::exporting_twice`，`test result: FAILED. 0 passed; 1 failed`）：

```text
first  chart.json sha256=ef444bff17801c2c0e15a812ead95914bbe5e6c538c8d335d2399b853c93ddf9 manifest.json sha256=eb950531780ec9370f8d564e4d8378ea66bb593400f080e57d50165536ad19e8 content_hash=32b370721b77029ba38dc1c6f4ded25dee6c3aae6c15065dd8c7577714c28f6a
second chart.json sha256=ef444bff17801c2c0e15a812ead95914bbe5e6c538c8d335d2399b853c93ddf9 manifest.json sha256=f50f11d0ee0411f23e316d2017d4d3b0177fc0875b178a9cec46dd6c118662cc content_hash=32b370721b77029ba38dc1c6f4ded25dee6c3aae6c15065dd8c7577714c28f6a

thread 'export::fate::tests::exporting_twice_produces_byte_identical_artifacts' panicked at crates\app-api\src\export\fate.rs:1026:9:
assertion `left == right` failed: manifest.json must be identical
```

字节 diff 里可以直接看到两处不同的字段值（原始数组尾部解码）：
`"exported_at": "SystemTime { intervals: 134393295704447078 }"` vs `"...134393295704599400"`。
即：护栏对「per-call 状态进产物」是敏感的，chart.json 相同但 manifest.json 不同 ⇒ 报「manifest.json must be identical」。

### M2 — 把世界 tick 写进清单（命盘不该随 tick 变）

改动：`FateManifest` 增加 `exported_at_tick: String`，构造时写 `state.meta.tick.to_string()`。

两条独立护栏同时变红（`20 passed; 1 failed` 与 `0 passed; 1 failed`）：

```text
thread 'export::fate::tests::the_written_artifact_names_every_field_fate_engine_computed' panicked at crates\app-api\src\export\fate.rs:1292:13:
manifest.json must not carry "exported_at": {

thread 'two_exports_are_byte_identical_and_ignore_the_world_tick' panicked at crates\app-api\tests\fate_chart_export.rs:268:5:
assertion `left == right` failed: the manifest must not depend on the world tick
```

（后者的 byte diff 里可见 `"exported_at_tick": "900"` vs `"5"`。）

### M3 — 拆掉 being id 的路径安全前置检查

改动：删掉 `paths::validate_relative(being_id_text)` 那一段（只留 `EntityId::from_base32`）。

原始失败文本（`cargo test -p app-api --lib export::fate`，`20 passed; 1 failed`）：

```text
test export::fate::tests::path_escape_attempts_are_refused_with_the_frozen_reason ... FAILED
thread 'export::fate::tests::path_escape_attempts_are_refused_with_the_frozen_reason' panicked at crates\app-api\src\export\fate.rs:1096:13:
assertion `left == right` failed: ".." must report the frozen path-escape reason, got "being-not-found"
  left: "being-not-found"
 right: "path-escape"
```

证明：`path-escape` 这个原因码不是「碰巧」出现的，它依赖那次显式的前置检查；拆掉后退化成 `being-not-found`（虽然仍然安全——非法字符串进不了解析——但契约要求的稳定码丢失了）。

### M4 — 拆掉死者检查

改动：`if !being.alive` → `if false && !being.alive`。

原始失败文本（`20 passed; 1 failed`）：

```text
test export::fate::tests::a_dead_being_is_refused ... FAILED
thread 'export::fate::tests::a_dead_being_is_refused' (21612) panicked at crates\app-api\src\export\fate.rs:1181:60:
a corpse has no chart: FateExportReport { schema_version: 1, export_kind: "chart", world_id: "66666666666666666666666666666666", being_id: "AEAAAAAAAAAAAAAAAAAAAAAAAD", ... content_hash: "25ed92e6ca69001556ddbcd2ba25dd23420de1cf1c5f740e6270730003561d93", chart_hash: "98ae92a0b565c9300eaadae3383ddffc0bc6ed9db6f2b8448db09a255e94c887", file_count: 1, bytes_written: "2273", created: true, source_tick: "12", source_revision: "4", correlation_id: "corr-test" }
```

即：拆掉后死者会被正常出盘并**写盘成功**（`created: true`），护栏红。

### M5 — 让内容摘要不再绑定 `files[]`

改动：`content_hash_of(FATE_EXPORT_KIND, &world_id_hex_owned, &[])`（传空文件表）。

原始失败文本：10 条测试同时变红，其中清单自绑定那条为：

```text
thread 'export::fate::tests::a_manifest_that_lies_about_its_files_is_refused' (22192) panicked at crates\app-api\src\export\fate.rs:1389:62:
export: ApiError { code: Internal, message: "the written manifest's content hash 7a61e8aff496e808acc65507f6593c640c507a677ee72dc271b41c5b854a89f5 does not bind its own files[] (32b370721b77029ba38dc1c6f4ded25dee6c3aae6c15065dd8c7577714c28f6a)", correlation_id: "corr-test", details: None }
```

同时红的还有 `a_tampered_artifact_fails_its_own_verification`、`a_destination_occupied_by_a_foreign_artifact_is_refused`、`exporting_twice_produces_byte_identical_artifacts`、`re_exporting_over_a_complete_artifact_is_an_idempotent_no_op`、`the_chart_does_not_change_when_the_world_ticks`、`the_proxy_birth_respects_the_world_year_length_and_is_stable`、`the_report_carries_the_digests_a_log_line_needs`、`a_lowercase_being_id_lands_in_the_same_canonical_directory`、`the_written_artifact_names_every_field_fate_engine_computed`。

### 10.1 变异过程中暴露的真实问题（不是形式记录）

1. **`bytes_written` 的语义我一开始写错了**：先按「chart + manifest」断言，测试红；读 `crates/app-api/src/export.rs` 发现世界导出是 `files.iter().map(|file| file.bytes).sum()`（只算 payload），于是把断言改成 `chart_bytes.len()`。这是「我错、实现对」的一次修正——如果当时改实现去迁就断言，就会让两种导出的 `bytes_written` 语义分裂。
2. **原因码的优先级是调用方可观察的契约**：集成测试最初把 `"../../../etc"` 当 **world_id** 传，期望 `path-escape`，实际得到 `world-not-found`——因为 world id 先按 32-hex 解析。这不是 bug，而是顺序契约（world 先、being 后），已写进第 3/4 节并在测试里用 `("../../../etc", being)` 显式钉住 `world-not-found`、用 `(world_hex, "../../../etc/passwd")` 钉住 `path-escape`。
3. **共享 workspace 的编译失败可能不是你的**：宿主门禁一度全红（`error[E0432]: unresolved import cognition_system::CognitionSystem`），定位到 `crates/world-sim/src/systems/cognition_system.rs` 正被另一并行切片改（LastWriteTime 就在几秒前）。按写作用域不能修，等待 ~20 s 后自行恢复。教训：先确认失败点在不在自己的写作用域内，再决定「修」还是「等」。