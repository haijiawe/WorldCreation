# JOB-0016-model-integrity 契约

## 1. 身份与状态

- job_id：JOB-0016-model-integrity
- 状态：completed
- owner：u-sidecar-hardening（施工，被运行时截断，未写验收记录） + 主理人（复核门禁、三条变异、`verification.md`）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：JOB-0012-training（CAP-111 的前两批切片）、JOB-0015-process-guard（同一 crate 的并行改动，已合入）
- 是否可与其他 job 并行：yes；原因：只新增 `crates/model-client/src/integrity.rs` 与 `crates/model-client/tests/model_integrity.rs`（均为新文件），对既有文件的改动仅限 `crates/model-client/Cargo.toml`（加两个依赖行）与 `src/lib.rs`（加一个 `pub mod` 与 re-export）。
- 并行时不会触碰的其他 owned paths：`crates/process-guard/**`（JOB-0015 所有）、`crates/model-client/src/sidecar/handle.rs` 的逻辑（只受 `cargo fmt` 影响，且 fmt 后无 diff 变化）。

## 2. 目标

用一句话写可观察结果：给 `model-client` 一个不联网、不 sleep、可确定性复现的模型文件校验入口——`verify_model_file` 对给定路径比对 size / sha256 并返回结构化判定，`check_disk_space` 在写入前回答"还差多少字节"，两者都有稳定 wire 码；大文件按 1 MiB 流式哈希，实测 508 MiB GGUF 的峰值工作集 5.6 MiB。

### 对应 capability

- `CAP-111` 模型下载、校验、更新：**只覆盖"校验"与"磁盘空间预检"两小块中的本地确定性部分**；下载、更新、断点续传仍未交付。判定见 `verification.md` 第 4 节，结论是**部分**，不是已交付。
- `CAP-110` 本地模型 sidecar 监督：无状态变化（本 job 不改 supervisor 逻辑）。

### 非目标

- 本批明确不做：任何下载（无 HTTP 客户端调用、无下载源、无 URL 配置）、断点续传、增量/差分更新、更新检查、进度回调、多模型清单/卸载、UI 入口。
- 不属于本批但发现的问题记录位置：`verification.md` 第 7 节（未验证与风险）。上一次 flaky 测试的修复属于同一委派任务的另一半，也记录在该文件第 3 节。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/model-client/src/integrity.rs        （新增）
crates/model-client/src/lib.rs              （加 `pub mod integrity;` 与 re-export）
crates/model-client/tests/model_integrity.rs（新增）
crates/model-client/Cargo.toml              （加 sha2 = "0.11"、fs4 = "0.13"）
jobs/JOB-0016-model-integrity/**            （本契约与 verification）
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**  crates/world-domain/**  crates/world-ai/**  crates/app-api/**
apps/studio/**       crates/fate-engine/**   crates/process-guard/**  assets/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。新增的是 `model-client` 内部的纯函数与结构体，无 serde 序列化格式承诺（wire 码是 `&'static str` 常量，见下）。
- 若 yes：不适用。补充说明：`docs/dependency-rules.json` **未修改**——`sha2`/`fs4` 是外部 crate，`boundary-check` 只约束 workspace 内部 crate 边与禁止技术，实测 `violations=0`。

## 4. 输入与约束

- 必读文档：`docs/06-feature-matrix.md`（CAP-111 行）、`jobs/JOB-0012-training/contract.md`、`jobs/JOB-0015-process-guard/verification.md`（同 crate 的写者约定）。
- 相关 ADR：无新增。
- 当前数据/快照版本：不涉及。
- 不可违反的不变量：
  1. `crates/model-client/src/lib.rs` 有 `#![forbid(unsafe_code)]` 与 `#![deny(missing_docs)]`——不能自己调 Win32 查询磁盘空间，必须走 crate；所有 `pub` 项必须有文档。
  2. 大文件不得整体读入内存（GGUF 常 4–40 GB）。
  3. 测试不得联网、不得依赖 `D:\NPC\apps\desktop\models\**` 下的真实文件（真实文件只在 `#[ignore]` 的测量里按 env 读取）。
  4. `SidecarError` 四变体冻结，不得为本 job 扩展。
- 未决事项及采用的默认：磁盘空间查询需要 unsafe FFI，而本 crate 禁止 unsafe、唯一允许 unsafe 的 `process-guard` 已由并行单元实现且不在本批写作用域 → 默认采用成熟 crate `fs4 0.13`（`fs2` 自 2020 年无维护，弃用）。实现者自行决定的第二个默认：sha256 比对前先比 size 并短路，不为已确定错误的文件浪费一次全量哈希。
- 安全能力：只读文件系统访问；不写模型目录；测试用 `std::env::temp_dir()` 下自建字节并清理。
- 禁止引入的依赖/技术：`tauri` / `rusqlite` / `react`（`docs/dependency-rules.json` 的 forbidden_technologies）；不得引入在 `model-client` 内需要 `unsafe` 的实现。

## 5. 设计摘要

- 模块与依赖边：`model-client` → `sha2 0.11`（已在 Cargo.lock 中，`tools/dev/boundary-check` 已用）、`fs4 0.13`（新，带 `errno`/`rustix`/`linux-raw-sys` 三个传递依赖）。无新的 workspace crate 依赖边；`boundary-check` `dependency_edges` 不变。
- 状态写者：无。`integrity` 是纯函数模块，不持有全局状态、不开线程、不缓存。
- 新命令/事件/proposal：无。暴露 API 为 `verify_model_file`、`hash_file_sha256`、`check_disk_space`，以及 `ExpectedModelFile` / `ModelFileStatus` / `ModelFileReport` / `FileDigest` / `DiskSpaceReport` / `IntegrityError`。
- 失败与降级：
  - "文件不对"是**结果**（`ModelFileStatus`），不是错误；"查不出来"才是错误（`IntegrityError`）。
  - 文件不存在 → `ModelFileStatus::Missing`（wire 码 `missing`），因为"还没装"是下载前的正常状态。
  - size 不符 → 立刻返回，不再哈希（`measured_sha256 = None`）。
  - 期望值为空 → 拒绝（`no_expectation`）：恒真的校验比没有校验更糟，因为它会被当成证据。
  - 期望 sha256 不是 64 位十六进制 → `invalid_expectation`（而不是静默按字符串比）。
  - 目录/设备 → `not_a_file`（Windows 上先取 metadata 再打开，因为 `File::open` 对目录返回"拒绝访问"，否则会被误报为 `read_failed`）。
  - 目标目录不存在 → `target_missing`；卷拒绝回答 → `space_query_failed`；空间不够 → `insufficient_space`。
- 性能规模与最坏输入：哈希常驻内存 = 1 个 1 MiB 缓冲区（`HASH_BUFFER_BYTES`），与文件大小无关；debug 构建 508 MiB 用 8.99 s（约 59 MB/s），release 构建 342 ms（约 1.5 GB/s）。size-only 校验是 O(1) 元数据操作。
- 回滚方案：删除两个新文件、回退 `Cargo.toml` 两行与 `lib.rs` 三处；`Cargo.lock` 中 `fs4`/`errno`/`rustix`/`linux-raw-sys` 四个块随之消失。本批未 commit。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `docs/06-feature-matrix.md` CAP-111 行："没有校验和" | 给定真实 508 MiB GGUF，计算 sha256 并与独立工具 `certutil` 逐字节一致 | sha256 必须按 `sha2` 实现计算，流式读取，结果小写十六进制 | `a_real_model_file_can_be_hashed_and_measured`（`#[ignore]`，env `WC_MODEL_FILE`）+ `certutil -hashfile` 交叉验证 |
| 同上："没有磁盘空间预检" | `check_disk_space(dir, n)` 返回 `available_bytes`/`total_bytes`/`shortfall_bytes()` | 空间不足与目录不存在/查询失败必须可区分 | `a_directory_with_room_reports_enough_space`、`a_directory_without_room_reports_the_shortfall`、`a_missing_directory_cannot_be_checked_for_space` |
| JOB-0012 的下载切片（未实现） | 无 | 本批**不实现**下载，此行为保留为未交付项 | `verification.md` 第 4 节逐条列出 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`a_file_that_matches_both_expectations_is_ok`、`a_size_only_expectation_passes_without_hashing`、`a_digest_only_expectation_does_not_compare_the_length`、`a_file_larger_than_one_read_buffer_is_hashed_completely`（3 MiB 跨缓冲区）。
- 边界/失败：`missing`、`size_mismatch`（且断言未被哈希）、`hash_mismatch`、`no_expectation`、`invalid_expectation`（4 种畸形输入）、`not_a_file`（目录）、`read_failed`（Windows 独占句柄）、磁盘空间三种。
- 确定性/golden：三个硬编码已知答案（空、`abc`、3 MiB 模式），不取自被测代码的输出。
- 回放/存档：不涉及。
- 权限/安全：只读既有模型文件；`read_failed` 用 `share_mode(0)` 造共享冲突，不改文件权限。
- UI/E2E：不涉及。
- 性能（如有）：`hash_elapsed` 随报告返回；508 MiB 实测 debug 8.99 s / release 0.342 s，峰值工作集 5.6 MiB。

### 验收命令（从仓库根运行）

```text
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-hard'
cargo test -p model-client --all-targets
cargo clippy -p model-client --all-targets -- -D warnings
cargo fmt -p model-client -- --check
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
```

每项必须记录真实退出码；不能只写"全绿"。真实记录见 `verification.md` 第 3 节。

### 完成定义

- 对应 CAP 有真实入口和证据：`verify_model_file` / `check_disk_space` 是 `pub` API 并有 re-export；CAP-111 仍判**部分**，未达"已交付"。
- 无越界依赖，生成物无 diff：`boundary-check` exit 0；未改 `docs/**`。
- 涉及状态时 golden/replay/round-trip 通过：不涉及。
- 涉及 AI 时离线和坏输出不会阻塞 tick：本模块同步阻塞调用者，由调用方决定放在哪条线程；未接入 tick 路径。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：(a) 把"有校验"误读成"下载已交付"；(b) `fs4` 新增 4 个锁文件包（含两个仅 Unix 的传递依赖）让 `Cargo.lock` 变大；(c) 大文件校验耗时若接入启动路径会拖慢启动（508 MiB release 0.34 s 可接受，4 GB 约 2.7 s，需要调用方决定是否每次启动都校验）。
- 失败检测：尺寸/摘要任一不符即返回结构化判定，调用方不需要解析错误字符串；wire 码由 `the_wire_codes_are_stable` 逐条钉死。
- 回滚步骤：见第 5 节回滚方案；未 commit，`git checkout -- crates/model-client/Cargo.toml crates/model-client/src/lib.rs Cargo.lock` 加删除两个新文件即回到 HEAD。
- 备份/数据恢复：不写模型目录，无数据可损。
- 需要人工确认的门：无（未引入 `unsafe`、未新增 workspace crate、未改 `docs/**`）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`model_client::integrity::{verify_model_file, hash_file_sha256, check_disk_space}` 及 `model_client::{ExpectedModelFile, ModelFileStatus, ModelFileReport, DiskSpaceReport, IntegrityError}`（已在 `lib.rs` re-export）。下载器应在写第一个字节前调用 `check_disk_space`，在 spawn sidecar 前调用 `verify_model_file`。
- 下一 job 入口：实现下载/续传者从 `docs/06-feature-matrix.md` CAP-111 行的剩余缺口出发，复用本 job 的 wire 码，不要新造一套。
- 若阻塞：不阻塞。