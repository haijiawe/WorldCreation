# JOB-0020-fate-chart-export 契约

> 本文件在开工前写定，实施过程中未改动目标与范围；所有与契约的偏差记入 `verification.md` 第 6 节。

## 1. 身份与状态

- job_id：`JOB-0020-fate-chart-export`
- 状态：completed（CAP-097 判定为**部分**，缺口见 §9 与 `verification.md` 第 6/7 节）
- owner：`u-fate-export`（由 `lead` 委派的实现单元）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：
  - `JOB-0010-fate-engine`：已交付 `FateChart`（纯整数、`f64` 不进结构），本 job 只消费不修改。
  - `JOB-0013-release-and-diagnostics` 切片 A（CAP-093）：已交付 `.wcexport/` 的路径安全规则、`RejectReason` 闭集、逐文件 sha256 清单与 `content_hash` 算法。本 job **复用**，不另造。
- 是否可与其他 job 并行：yes。本单元只新增 `crates/app-api/src/export/fate.rs` 与一个集成测试文件，对共享文件（`export.rs`、`lib.rs`、`test_support.rs`、`Cargo.toml`、宿主 `lib.rs`）只做**追加式**改动，不重排既有条目。
- 并行时不会触碰的其他 owned paths：`crates/world-sim/**`、`crates/world-domain/**`、`crates/world-store/**`、`crates/world-ai/**`、`crates/model-client/**`、`crates/process-guard/**`、`crates/agent-runtime/**`、`crates/world-gen/**`、`tools/**`、`tests/**`、`justfile`、`docs/**`、`assets/**`、`apps/studio/src/**`。

## 2. 目标

用一句话写可观察结果：**给定 `world_id` + `being_id`，`app_api::export_fate_chart` 把该 being 的命盘算出来并落成一个独立目录 `<data_dir>/worlds/<world_id>/exports/fate-<being>/`，内含全字段 `chart.json` 与逐文件 sha256 的 `manifest.json`；同一输入两次导出逐字节相同；四条路径逃逸与五类错误各有稳定原因码。**

### 对应 capability

- `CAP-097`：命盘导出（本 job 的唯一交付目标；现状「未交付」，缺口「命盘导出无路径」）。
- `CAP-073`：fate-engine 命盘计算（上游，已交付；本 job 只调用 `fate_engine::compute_chart`）。
- `CAP-093`：世界导出的路径安全与清单写法（复用其规则与原因码词汇）。

### 非目标

- **不做 UI**：`apps/studio/src/**`（前端 TS）一行不改。宿主只多一条 IPC 命令 `export_fate_chart`，前端按钮/面板/路由不在本切片，缺口如实记录。用户影响：桌面端暂时没有入口，只能通过 IPC 或库调用触发。
- **不做批量导出**：一次一个 being。批量（全 being、跨世界）需要先定「导出配额与命名冲突」契约，不在本批。
- **不做命盘导入**：只有导出。反向导入需要先决定「导入的 chart 是否允许与重算结果不一致」，属于独立决策。
- **不做时区/真太阳时输入**：世界数据里没有地理（无经纬度），派生出生输入用代理太阳时（见 §5）。真时区需要先给 `Location` 加地理字段（`crates/world-domain` / `world-sim`，不在本单元写作用域）。
- **不做历表向量**：不引入外部星历，`fate-engine` 的节气/太阳黄经仍是其既有近似；本 job 不改变其精度，也不新增 golden 历表。
- **不补 `五行局` 与 `命宫` 支序**：`FateChart` 冻结类型里没有这两个字段（`crates/fate-engine/src/ziwei.rs:162` 算了 `five_element_bureau` 却丢弃），补齐需要改冻结类型并重跑 88 条 fate-engine 测试，且 `crates/fate-engine/src/lib.rs` 当时正被另一并行切片改动。本 job 导出现有全部字段，并在 `verification.md` 第 6 节写明缺口与精确补救位置。
- 不属于本批但发现的问题记录位置：`verification.md` 第 7 节「未验证与风险」。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/app-api/**
crates/fate-engine/**
apps/studio/src-tauri/**
jobs/JOB-0020-fate-chart-export/**
```

实际触及（全部为追加，无删除、无重排）：

```text
crates/app-api/src/export/fate.rs            新增
crates/app-api/tests/fate_chart_export.rs    新增
crates/app-api/src/export.rs                 追加 mod + pub use
crates/app-api/src/lib.rs                    追加 re-export
crates/app-api/src/test_support.rs           抽出 seed_world_with（seed_world 语义不变）
crates/app-api/Cargo.toml                    追加 fate-engine 依赖
crates/fate-engine/src/lib.rs                追加 3 个公开项（2 const + 1 fn）
apps/studio/src-tauri/src/lib.rs             追加第 9 条 IPC + 2 条测试断言
apps/studio/src-tauri/Cargo.lock             由 cargo 自动更新（app-api → fate-engine 边）
jobs/JOB-0020-fate-chart-export/contract.md  本文件
jobs/JOB-0020-fate-chart-export/verification.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**        （只读：Being / WorldState / require_being_alive 语义来源）
crates/world-domain/**     （只读：EntityId / WorldId / WorldClock / LocalDateTime）
crates/world-store/**      （只读：WorldPaths）
crates/world-ai/**  crates/model-client/**  crates/process-guard/**
crates/agent-runtime/**    crates/world-gen/**
tools/**  tests/**  justfile  docs/**  assets/**  apps/studio/src/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。
  - `SchemaVersion` **未升**。命盘是**派生视图**，不进 `WorldState`，因此不触碰快照/schema 版本。实施中没有出现「必须进状态才能导出」的情形。
  - tick 顺序、RNG、`WorldState` 字段一律未动。
- 新增的是**旁路产物格式**：`fate` 清单 v1（`FATE_EXPORT_SCHEMA_VERSION = 1`），与 `.wcexport` 清单**同族但不同 schema**（`.wcexport` 清单硬性要求 `world.wcsnap`，命盘没有快照）。两者共用同一个 `content_hash` 文本算法（`export.rs::content_hash_of` → `manifest::Manifest::compute_content_hash`），保证仓库里只有一份内容摘要定义。
- `ApiError::ErrorCode` **未新增变体**（10 个变体的冻结 wire 字符串有测试钉住）。命盘的稳定原因码走 `ApiError.details.reason`，全部映射到 `ErrorCode::InvalidArgument`；导出后自校验失败映射 `INTERNAL`。
- 需要串行的其他 job：无。若后续 job 要改 `FateChart` 字段（补 五行局/命宫），必须同步升 `fate_engine::CHART_SCHEMA_VERSION`，那时本清单的 `chart_schema_version` 会变，属预期。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-097 / CAP-073 行）、`crates/fate-engine/src/**`、`crates/app-api/src/export.rs`（CAP-093 切片 A）、`crates/app-api/src/lib.rs`、`apps/studio/src-tauri/src/lib.rs`、`crates/world-sim/src/applier.rs`（`require_being_alive`）。
- 相关 ADR：无新增 ADR；沿用 CAP-093 的路径安全结论与 JOB-0010 的「无 IO / 无时钟 / 无 f64 进命盘」结论。
- 当前数据/快照版本：`SchemaVersion` 未变（本 job 不写状态）。
- 不可违反的不变量：
  1. **确定性**：同一 `(world_id, being_id)` 的命盘产物逐字节相同；清单里没有任何时间戳、tick 或 per-call 状态。
  2. **纯整数**：`FateChart` 及其所有字段不含 `f64`；派生出生输入全程整数（sha256 摘要字节 → 整数字段）。
  3. **路径安全**：目录名只能由**解析后**的 `EntityId` 生成（`fate-<26 位 base32>`），调用方字符串永不进入路径；复用 `paths::validate_relative` 与 `paths::ensure_artifact_directory`。
  4. **只读世界**：导出只读最新**已提交**存档，绝不写入世界目录内的存档/索引；产物只在 `<world root>/exports/` 下。
  5. **禁碰他人代码**：`world-sim`/`world-domain`/`world-store` 只读调用，不改一行。
  6. **不升 `SchemaVersion`**。
- 未决事项及采用的默认：
  - 「being 没有出生记录」→ 采用**确定性代理出生输入**（`fate-chart-proxy/1` 域分隔的 sha256：world_id + world_seed + being_id.raw()），并在 `chart.json` 的 `input` 块里如实写出代理时钟与 0 经纬度。默认值写入 §5。
  - 「死者能否出盘」→ **不能**，返回 `being-not-alive`，语义与 `crates/world-sim/src/applier.rs:800 require_being_alive` 对齐（尸体不产生新目标、不形成新记忆，这里同样不产生新命盘）。
- 安全能力：无新增权限位；导出目录固定在世界目录内，不做任意路径写。
- 禁止引入的依赖/技术：不引入新 crate（只加 workspace 内 `fate-engine` 边，`docs/dependency-rules.json:399` 已允许）；不引入 `rand`、`std::time`（`export` 模块内零时间调用）；不用浮点进任何被哈希的结构。

## 5. 设计摘要

- 模块与依赖边：`app-api` → `fate-engine`（`docs/dependency-rules.json` 第 399 行已允许，`io_free` 规则不受影响）。新代码在 `crates/app-api/src/export/fate.rs`，作为 `export` 的子模块，因此可调用 `super::committed_snapshot` / `super::decode_snapshot` / `super::decode_world_state` / `super::write_artifact` / `super::audit_error` / `super::content_hash_of` / `super::hash::*` / `super::paths::*` / `super::manifest::{FileRecord}`，不必放宽任何模块可见性，也不必复制 CAP-093 的规则。
- 状态写者：**无**。本模块不写 `WorldState`、不写存档、不写索引。
- 新命令/事件/proposal：宿主新增第 9 条 IPC `export_fate_chart(app, world_id, being_id) -> Result<FateExportReport, ApiError>`；无新事件、无新 proposal。
- 失败与降级：全部失败都有稳定原因码（§5.3），不静默降级。产物写一半由 `super::write_artifact` 的 staging + rename 保证不会留下半个目录。
- 性能规模与最坏输入：单次导出 = 读一次最新存档 + 一次 `compute_chart` + 写两个小文件（实测 `chart.json` 2270 B、`manifest.json` 455 B）。预算上限沿用 CAP-093 的 `MAX_FILE_BYTES = 512 MiB` / `MAX_TOTAL_BYTES = 2 GiB`，超限返回 `too-large`。
- 回滚方案：删掉 `crates/app-api/src/export/fate.rs` 与 4 处追加（`export.rs` 的 `mod fate;` + `pub use`、`lib.rs` 的 re-export、`Cargo.toml` 的依赖、宿主的命令与 handler 条目）即完全回退；产物只是磁盘上的独立目录，删除 `exports/fate-*` 不影响力任何世界状态。

### 5.1 产物布局（唯一合法形状）

```text
<data_dir>/worlds/<world_id 32 hex>/exports/fate-<being 26 base32>/
├── chart.json        # FateChart 全字段（input / bazi / ziwei）
└── manifest.json     # 上述清单，逐文件 sha256 + 生成器版本 + chart schema 版本
```

`manifest.json` 字段（`#[serde(deny_unknown_fields)]`，无时间戳）：

| 字段 | 值 |
|---|---|
| `schema_version` | `1`（`FATE_EXPORT_SCHEMA_VERSION`） |
| `export_kind` | `"chart"`（`FATE_EXPORT_KIND`；CAP-093 的 `EXPORT_KINDS` 里本就含 `"chart"`） |
| `generator_version` | `env!("CARGO_PKG_VERSION")` of `fate-engine`（`0.1.0`） |
| `chart_schema_version` | `fate_engine::CHART_SCHEMA_VERSION` = `1` |
| `world_id` | 32 位小写 hex |
| `being_id` | 26 位大写 base32（规范形式，非调用方原样） |
| `content_hash` | 复用 CAP-093 算法：`"wcexport/1\n" + kind + "\n" + world_id + "\n"` 后接排序后的 `<path>\t<sha256>\t<bytes>\n` |
| `files[]` | `{path, sha256, bytes}`，按 path 排序，恰好一项 `chart.json` |

### 5.2 代理出生输入的默认值（诚实标注，不是真实历法）

`Being` 没有出生时刻，世界也没有地理，因此 `BirthInput` 由稳定事实确定性推导（`derive_birth_input`）：

| 字段 | 取值 |
|---|---|
| 摘要 | `Sha256(b"fate-chart-proxy/1" ‖ world_id.to_hex() ‖ world_seed.to_be_bytes() ‖ being_id.raw().to_be_bytes())` |
| `local.year` | `1 + u32::from_be_bytes(d[0..4]) % 4096`，再向上扫到与 `days_per_year` 同闰型 |
| `local.day_of_year` | `u16::from_be_bytes(d[4..6]) % days_per_year` |
| `local.hour` / `minute` / `second` | `d[6] % 24` / `d[7] % 60` / `d[8] % 60` |
| `local.is_epoch_boundary` | `false` |
| `clock` | `day_length_ticks 86_400`、`ticks_per_hour 3_600`、`days_per_year`（沿世界 365/366，非法值回落 365）、`epoch_name "fate-proxy-solar"`、`epoch_start_tick 0`、`time_zone_offset_ticks 0` |
| `longitude_east_milli` / `latitude_north_milli` | `0` / `0` |

**世界 tick、revision、being 的 hunger/energy/name 都不是输入**：命盘是先天盘，不能随 tick 变化。这一点由两条测试钉住（`the_chart_does_not_change_when_the_world_ticks`、`two_exports_are_byte_identical_and_ignore_the_world_tick`）。

### 5.3 原因码闭集（`FATE_EXPORT_REASONS: [&str; 9]`）

| 码 | 触发条件 | `ErrorCode` |
|---|---|---|
| `world-not-found` | `world_id` 不是 32 hex / 世界目录不存在 / 无已提交存档 | `INVALID_ARGUMENT` |
| `being-not-found` | being id 非 26 位 base32 / kind 不是 Being / 世界里没有该 being | `INVALID_ARGUMENT` |
| `being-not-alive` | `being.alive == false` | `INVALID_ARGUMENT` |
| `destination-not-writable` | `exports/` 建不出来、目标已被**不同**产物占用、`write_artifact` 失败 | `INVALID_ARGUMENT` |
| `too-large` | chart 或总量超过 `Budget`（默认 512 MiB / 2 GiB） | `INVALID_ARGUMENT` |
| `path-escape` | being id 含 `..`、盘符、UNC、绝对路径、反斜杠、控制字符等（CAP-093 词汇） | `INVALID_ARGUMENT` |
| `symlink` | `exports/` 是软链/junction，或 canonical 结果跑出世界目录 | `INVALID_ARGUMENT` |
| `case-collision` | 复用 CAP-093 的清单级检查（当前单文件产物不可达，保留为闭集成员） | `INVALID_ARGUMENT` |
| `not-a-directory` | `exports` 路径被普通文件占用 | `INVALID_ARGUMENT` |

导出后自校验（清单绑定自己的 `files[]`、`chart.json` 重算 sha256）失败 → `INTERNAL`，因为那时是代码 bug，不是调用方错误。

### 5.4 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `crates/app-api/src/export.rs:382 write_artifact` | 目标已存在时拒绝，staging + rename，清单最后写 | 命盘复用同一函数，不重写写入器 | 全部导出正向测试 |
| `crates/app-api/src/export/paths.rs` `RejectReason::as_str()` | `path-escape`/`symlink`/`case-collision`/`too-large`/`not-a-directory` | 命盘直接使用这五个词，不新造 | `vocabulary_tests::the_path_reasons_are_the_cap_093_words_not_new_ones` |
| `crates/world-sim/src/applier.rs:800 require_being_alive` | 死者与不存在的实体是两种不同拒绝 | 命盘同样区分 `being-not-alive` / `being-not-found` | `a_dead_being_is_refused`、`an_unknown_being_is_refused` |
| `crates/fate-engine/src/lib.rs` 确定性测试 | 同一 `BirthInput` 多次 `compute_chart` 逐字节相同 | 导出端保证同一 `(world, being)` 输入相同 → 产物相同 | `exporting_twice_produces_byte_identical_artifacts`、集成 `two_exports_…_ignore_the_world_tick` |
| `crates/app-api/src/export/manifest.rs:151 compute_content_hash` | 内容摘要绑定 `files[]` | 命盘清单用同一算法，因此也绑定自己的 `files[]` | `a_manifest_that_lies_about_its_files_is_refused` |

旧行为被有意放弃的部分：无（本 job 是纯新增路径，不改任何既有行为）。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：
  - `app-api` 单测（`export::fate::tests`）18 条 + 词汇表 3 条，覆盖导出、幂等、字段完整性、报告摘要。
  - `crates/app-api/tests/fate_chart_export.rs` 集成测试 5 条：只走公开 API（真实存档 + 真实 `export_fate_chart`），断言磁盘字节。
- 边界/失败：
  - 未知世界、非世界 id、未知 being、非法 being id、死者、超预算（注入 `Budget`）、`exports` 被文件占用、目标被外来产物占用、清单谎报 `files[]`、产物被篡改。
- 确定性/golden：
  - `exporting_twice_produces_byte_identical_artifacts`（同世界两次导出）。
  - `two_exports_are_byte_identical_and_ignore_the_world_tick`（tick 5 vs 900 的**两个不同世界**，manifest 也逐字节相同）。
  - `re_exporting_over_a_complete_artifact_is_an_idempotent_no_op`（`created == false`）。
- 回放/存档：不适用——命盘不进存档，导出只读最新已提交存档。
- 权限/安全：
  - `path_escape_attempts_are_refused_with_the_frozen_reason`：8 种逃逸（`..`、`../../../etc`、`C:\Windows\System32`、`\\server\share\fate`、`D:\evil`、`fate-../../etc`、`/absolute/etc`、`....//....//etc`）。
  - `a_junction_at_the_exports_root_cannot_redirect_the_export`（Windows `mklink /J`；建不出 junction 时打印 `UNAVAILABLE:` 并早退，不静默通过）。
  - `an_exports_root_that_is_a_file_is_refused`（`not-a-directory`）。
  - `a_lowercase_being_id_lands_in_the_same_canonical_directory`（同一 being 两种写法映射到同一目录）。
- UI/E2E：**不做**（前端不在本切片）。宿主侧用两条测试代替：命令注册的冻结断言 + 拒绝路径的日志/原因码断言。
- 性能（如有）：不做基准；记录实测字节数即可。

### 验收命令（从仓库根运行）

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-fateexp'
cargo test -p app-api --all-targets
cargo test -p fate-engine --all-targets
cd apps\studio\src-tauri; cargo test -p studio-host --all-targets   # 独立 workspace
cd D:\WorldCreation
cargo clippy -p app-api -p fate-engine --all-targets --all-features -- -D warnings
cargo fmt -p app-api -p fate-engine -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

每项的真实退出码与计数见 `verification.md` 第 3 节（不写「全绿」，写实测数字）。

### 完成定义

- 对应 CAP 有真实入口和证据：`app_api::export_fate_chart`（库入口）+ 宿主 IPC `export_fate_chart`；产物与清单实测落盘（`verification.md` 第 3 节贴出真实 `Get-ChildItem -Recurse` 与清单实例）。
- 无越界依赖，生成物无 diff：`boundary-check` `violations=0`。
- 涉及状态时 golden/replay/round-trip 通过：本 job 不涉状态；确定性由逐字节比较覆盖。
- 涉及 AI 时离线不阻塞 tick：不涉 AI。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job：UI、批量导出、命盘导入、时区/地理、`五行局`/`命宫` 字段、历表向量——逐条写在 `verification.md` 第 7 节，不以 TODO 隐藏在代码里。

## 7. 风险与恢复

- 主要风险：
  1. **代理出生输入被误当成真实历法**。缓解：`chart.json` 的 `input` 块显式写着 `epoch_name: "fate-proxy-solar"`、经纬度 0、时区 0；文档与清单注释都标注「代理」，不声称天文精度。
  2. **并行切片同时改 `crates/fate-engine/src/lib.rs`**。缓解：只追加 3 个公开项，不动既有条目；实施中确实遇到 `world-sim` 被另一切片短暂改坏导致编译失败，等其修好后重跑（见 `verification.md` 第 7 节）。
  3. **产物目录被占用时的语义**：已存在**相同**产物返回 `created = false`（幂等）；已存在**不同**产物则拒绝（`destination-not-writable`），绝不覆盖。风险是调用方需要先删除旧目录，属于有意的安全取舍。
- 失败检测：任何一条门禁变红；`content_hash` 与 `chart_hash` 都进日志，支持粘贴比对。
- 回滚步骤：删除 `exports/fate-*` 目录（纯派生产物，无状态影响）；代码回滚见 §5「回滚方案」。
- 备份/数据恢复：不需要。导出不修改世界存档。
- 需要人工确认的门：若未来要把 `五行局`/`命宫` 补进 `FateChart`，需要改冻结类型并升 `CHART_SCHEMA_VERSION`，属需人工确认的门。

## 8. 交接

- 完成后哪些路径供下一 job 使用：
  - `app_api::export_fate_chart`、`FateExportReport`、`FATE_EXPORT_REASONS`、`FATE_EXPORT_KIND`、`FATE_EXPORT_SCHEMA_VERSION`、`CHART_FILE`（均从 `app_api` 根 re-export）。
  - `fate_engine::ENGINE_VERSION`、`fate_engine::CHART_SCHEMA_VERSION`、`fate_engine::civil_year_days`。
  - 测试夹具 `app_api::test_support::seed_world_with`（`#[cfg(test)]`，仅 crate 内可用）。
  - 证据入口：`WCE_FATE_EXPORT_DIR=<dir> cargo test -p app-api --test fate_chart_export leaves_the_evidence -- --nocapture`，会在指定目录留下真实产物。
- 下一 job 入口：
  - UI 切片：在 `apps/studio/src/**` 增加按钮，调用 IPC `export_fate_chart`，展示 `FateExportReport`（`created`、`content_hash`、`directory`）。
  - 命盘完整性切片：在 `crates/fate-engine/src/ziwei.rs:162` 保留 `bureau`、在 `crates/fate-engine/src/chart.rs` 的 `ZiweiChart` 增加 `five_element_bureau` 与 `life_palace_branch` 两字段，升 `CHART_SCHEMA_VERSION` 到 2，再让 `export_fate_chart` 原样导出。
- 若阻塞：无。本 job 未出现「必须进 `WorldState` 才能导出」的情形，因此不构成阻塞项。