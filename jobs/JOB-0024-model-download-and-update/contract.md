# JOB-0024-model-download-and-update 契约

## 1. 身份与状态

- job_id：JOB-0024-model-download-and-update
- 状态：completed（实现 + 测试 + 变异 + 文档）；CAP-111 判定见 `verification.md` 第 8 节，仍为**部分**
- owner：u-model-fetch（施工单元，委派自 lead）
- 开始日期：2026-11-17
- 依赖 job / 外部决策：JOB-0016-model-integrity（提供 `verify_model_file` / `hash_file_sha256` / `check_disk_space` 与 11 个稳定 wire 码——委派单写 12，实测 `integrity.rs` 的 `pub const CODE_*` 为 11；本 job 直接复用，未改动其语义）；JOB-0015-process-guard（同一 crate 的并行改动，已合入）
- 是否可与其他 job 并行：yes；原因：唯一被修改的既有文件是 `crates/model-client/src/lib.rs`（加一行 `pub mod` + re-export）、`crates/model-client/Cargo.toml`（给 reqwest 加一个 feature）、`crates/model-client/src/integrity.rs`（只改模块文档里一句已经过时的话，不动代码）。其余全部是**新文件**。
- 并行时不会触碰的其他 owned paths：`crates/process-guard/**`、`crates/world-*/**`、`crates/app-api/**`、`apps/**`、`crates/agent-runtime/**`、`tools/**`、`tests/**`、`docs/**`（含 `docs/dependency-rules.json`，见第 5 节说明为何不需要改）。

## 2. 目标

用一句话写可观察结果：给 `model-client` 一个**能中断、能续传、下载完必然校验**的取文件通道——给一个 `http(s)` URL 与「期望大小 + 期望 sha256」，它把字节按 256 KiB 块流式写进目标路径旁的 `.part` 文件，写前先问磁盘够不够，写完先整文件校验再原子改名成正式模型；中途取消/断网/超时留下的 `.part` 下次用 HTTP `Range` 续传，续传后仍对整文件校验；另有一个纯函数式更新判定告诉调用方「已是最新 / 需要下载 / 大小不符要重下 / 摘要不符要重下」。

### 对应 capability

- `CAP-111` 模型下载、校验、更新：本 job 补上**下载、更新判定、断点续传、进度回调、取消/停顿超时**，使该 capability 从「有校验、无取文件」变成「取文件通道完整且被测」。但 CAP-111 仍缺「自动更新服务器的接线」与「侧边车真正调用它」两段，因此**整体判定仍为「部分」**（详见 `verification.md` 第 8 节）。不在本 job 里假装已交付。
- `CAP-110` 本地模型 sidecar 监督：无状态变化（本 job 不改 supervisor 逻辑，也不让 sidecar 开始下载）。

### 非目标

- 本批明确不做：自动更新服务器（清单拉取、后台检查、定时轮询）、把 fetcher 接进 `sidecar` 的启动路径、UI 进度条接线、多模型清单/卸载、差分/增量补丁、代理、HTTP 认证、多源镜像与测速选源、`.part` 断点元数据的持久化（ETag/Last-Modified/分块表）、总超时（只做停顿超时）、种子/校验和不匹配时的降级重试策略。
- 不属于本批但发现的问题：`verification.md` 第 6 节（偏差）、第 7 节（未验证与风险）。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/model-client/src/fetch.rs            （新增，1629 行，含 9 个内联单测）
crates/model-client/src/lib.rs              （加 `pub mod fetch;` + 15 个 re-export + 模块文档一条）
crates/model-client/src/integrity.rs        （只改模块文档第 19–24 行那段过时声明）
crates/model-client/Cargo.toml              （reqwest features 加 `blocking`；不新增 crate）
crates/model-client/tests/model_fetch.rs       （新增，1266 行，24 个集成测试）
crates/model-client/tests/model_fetch_real.rs  （新增，444 行，1 个 `#[ignore]` 真实大文件 e2e）
jobs/JOB-0024-model-download-and-update/**     （本契约与 verification）
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/**、crates/app-api/**、apps/**、crates/agent-runtime/**   （其它施工单元在写）
crates/world-store/**、crates/world-ai/**、crates/world-domain/**
crates/fate-engine/**、crates/world-gen/**、crates/process-guard/**
tools/**、tests/**（`crates/model-client/tests/**` 属本 job）、docs/**、justfile、packages/**、assets/**
```

`docs/dependency-rules.json` 名义上可改（需 rationale + 过 boundary-check），**实际未改**：本 job 没有新增任何 external crate，只给已在依赖表里的 `reqwest = "0.12"` 多开了一个 `blocking` feature（同一个包、同一个版本、同一个 registry）。boundary-check 于 2026-11-17 复核通过，结论行见 `verification.md` 第 3 节。

## 4. 约束（硬性）

1. **crate 顶栏约束不许放宽**：`crates/model-client/src/lib.rs` 的 `#![forbid(unsafe_code)]` 与 `#![deny(missing_docs)]` 保持原样。实现里没有 `unsafe`；所有 `pub` 项都有 doc 注释（含每个 `pub` 字段、每个 wire 码常量）。
2. **既有测试不许变红**：`cargo test -p model-client --all-targets` 基线实测 **111 passed / 4 ignored**（委派单写的是 3 ignored，实测每目标 `test result` 相加为 4：`anthropic_real` 1、`model_integrity` 1、`real_model` 1、`sidecar_spawn` 1；以实测为准，两行都记在 `verification.md` 第 3 节）；交付后 **144 passed / 5 ignored**（新增 33 个通过：`fetch.rs` 内联单测 9 个 + `tests/model_fetch.rs` 24 个；新增 1 个 ignored：`tests/model_fetch_real.rs` 的真实大文件 e2e）。没有删除、没有 `#[ignore]` 掉任何既有测试。
3. **测试不访问公网**：集成测试全部打本地回环假服务器（自建 `TcpListener`，`bind("127.0.0.1:0")` 由内核分配端口，**没有硬编码端口**；`unused_loopback_port()` 只用于「故意连不上的地址」）。真实模型 e2e 也是本地回环 http 服务器，标 `#[ignore]`。
4. **私有 target 目录**：全部编译/测试用 `$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-fetch'`，未使用 `.tmp\target-main`。收尾已删除该目录，释放量见 `verification.md` 第 3 节。
5. **顺序**：每次落盘都能 `cargo check -p model-client` 通过；测试全绿后才做变异；变异还原后才写文档。
6. **不把墙钟塞进被测分支**：`stall_timeout` 走 reqwest 的 io deadline，测试用 300 ms 停顿阈值 + 4 s 宽松上界断言，不做「恰好 N 毫秒」的断言；进度测试只断言单调不减与末值，不断言采样次数（真实 e2e 里采样次数只打印、不断言）。

## 5. 设计与关键决策

### 5.1 为什么是同步 blocking API

下载是**顺序 IO + 同步进度回调**，而 JOB-0016 的 `verify_model_file` 也是同步的。用 `reqwest::blocking` 让「写块 → 回调 → 校验 → 改名」在一条线程上线性发生，没有中途 `await` 点，因此不存在「校验通过前另一个任务把 `.part` 改名」这类竞态，也就没有锁。代价与约束写在文档注释里：**必须在普通 OS 线程调用；在 tokio 运行时内要用 `spawn_blocking`**，否则 reqwest 的 blocking 客户端会在 `Runtime::enter()` 处 panic（debug 断言）。

### 5.2 坏 `.part` 的策略：校验失败就删

校验失败（`hash_mismatch` / `size_mismatch`）时**删除 `.part`**，返回 `FetchError::VerificationFailed(Box<ModelFileReport>)`，正式文件路径完全不被触碰（旧模型原样保留）。理由：`.part` 的存在意义是「一段可以续传的正确前缀」，而摘要不符意味着这段前缀本身是错的（典型来源是代理返回的 HTML 错误页、被磁盘写坏的数据）；留着它会让**之后每一次**续传都在错误前缀上继续，最终每次都失败且每次都白跑一遍 532 MB 的哈希。删除是唯一能让下一次重试自愈的选择。
其余失败（取消、截断、超时、HTTP 状态、字节超限、IO）**保留 `.part`**，所以重试是廉价的续传而不是从零开始——这条语义由 `FetchError::keeps_partial_file()` 对外表达，并有单测钉死。

### 5.3 原子改名

校验通过后用 `std::fs::rename(part, target)`（同一目录内，同一卷）。Windows 上 `rename` 不能覆盖既有文件，因此失败时退化为 `remove_file(target)` 再 `rename`；两步之间若进程被杀，最坏结果是「没有正式文件 + 有一个可续传的 `.part`」，不会出现「一个字节数对但内容错的正式模型」。所有测试都断言了「校验失败后正式路径要么不存在、要么仍是旧文件」。

### 5.4 进度回调

`FnMut(FetchProgress)`，样本字段 `downloaded_bytes` / `total_bytes` / `resumed_from_bytes`。`pump` 在第一个字节前发一次（续传时即为前缀长度）、每块后发一次、body 写完发一次；零传输路径（已就绪、完整 `.part` 直接安装）各发一次终值。测试断言：单调不减、不超过 total、`total_bytes == Some(total)`、末值等于 total、`is_complete()`、`fraction_milli() == Some(1000)`。

### 5.5 取消与超时

- 取消：`CancelToken`（复用 `port::CancelToken`），在**块与块之间**检查，取消时保留已落盘前缀并返回 `cancelled`。
- 字节上限：`FetchLimits::max_bytes`，超过就停在该字节数并返回 `byte_cap_exceeded`（默认上限 = 期望大小，所以「服务器发得比声明的多」会被截断而不是把磁盘写爆）。
- 停顿超时：`FetchLimits::stall_timeout`，作为 reqwest 每次 read 的 io deadline；超时返回 `timeout`，保留前缀。
- **未做**：总超时（wall-clock deadline）。理由见 `verification.md` 第 6 节。

### 5.6 更新判定（纯函数优先）

`classify_report(&ModelFileReport) -> UpdateVerdict` 是纯函数，四个闭集码：`up_to_date` / `needs_download` / `size_mismatch_redownload` / `hash_mismatch_redownload`。`decide_update(path, expected)` 只做「读一次报告 + 探一次 `.part` 长度」的薄壳，返回 `UpdateDecision { target_path, verdict, report, partial_bytes, expected }`，`partial_bytes` 让调用方能预估续传能省多少。单测表驱动钉死四种输入 → 四种输出。

## 6. 验收标准（逐条可验）

| # | 标准 | 判定方式 |
|---|---|---|
| A1 | 给 URL + 期望大小 + 期望 sha256，能下载并落地；落地文件与源逐字节相同、sha256 相符 | `a_model_is_downloaded_verified_and_installed`（并复跑 `verify_model_file` 断言 `is_ok`） |
| A2 | 流式写，内存峰值与模型大小无关 | 代码只有一块 `vec![0; FETCH_CHUNK_BYTES]`（256 KiB）+ reqwest 自身缓冲；真实 532,517,120 B 模型 e2e 通过（说明不需要把文件读进内存） |
| A3 | 写前磁盘预检，不足则一个网络请求都不发 | `a_full_disk_is_refused_before_the_first_request`（断言 `requests()==0` 与 `samples` 为空）、`a_disk_with_just_enough_room_is_accepted`（差 1 字节也拒） |
| A4 | 下载后必校验大小 + sha256，通过才改名 | `a_download_with_the_wrong_digest_is_refused_and_installs_nothing`、`a_body_shorter_than_the_expected_size_is_reported_as_truncated` |
| A5 | 校验失败不产生半个正式文件；旧模型不被破坏 | `a_failed_download_never_replaces_the_installed_model`（断言 target 仍等于旧内容）、`calling_fetch_twice_installs_the_model_once` |
| A6 | `Range` 续传；206 才续、200 则从头下 | `a_resumed_download_is_byte_identical_to_a_one_shot_download`、`a_server_that_ignores_the_range_header_restarts_from_zero`、`a_206_that_does_not_continue_where_the_part_ends_is_refused` |
| A7 | 续传结果与一次性下载逐字节相同 | `a_resumed_download_is_byte_identical_to_a_one_shot_download`（逐字节比较整个文件）；真实 e2e 里 `first_difference == None` |
| A8 | 四种更新判定全部走闭集码、纯函数可单测 | `the_four_update_verdicts_follow_the_manifest`、`the_update_decision_reports_how_much_a_resume_would_keep`、`an_update_decision_refuses_an_expectation_it_cannot_use` |
| A9 | 进度回调单调、末值等于总长 | `assert_progress_is_honest`（每个下载类测试都调用） |
| A10 | 取消/超时后保留可续传前缀、无僵尸线程 | `cancelling_stops_the_transfer_and_leaves_a_resumable_prefix`、`a_stalled_connection_times_out_and_keeps_the_prefix`、`a_byte_budget_stops_the_transfer_where_it_says` |
| A11 | 非法 URL / 非 http(s) scheme 在任何副作用之前被拒 | `a_source_url_that_is_not_http_is_refused_before_anything_happens` |
| A12 | 既有基线测试不变红 | 全量测试 111 passed / 4 ignored → 144 passed / 5 ignored（第 4 节第 2 条） |
| A13 | ≥3 条真变异让测试变红，含「校验失败也改名」 | 4 条真红 + 1 条预期存活，原文见 `verification.md` 第 5 节 |

## 7. 交付物清单

1. `crates/model-client/src/fetch.rs` —— 实现（新模块）。
2. `crates/model-client/src/lib.rs` / `Cargo.toml` / `integrity.rs` 文档 —— 接线与小修。
3. `crates/model-client/tests/model_fetch.rs` —— 24 个集成测试（回环假 HTTP 服务器）。
4. `crates/model-client/tests/model_fetch_real.rs` —— `#[ignore]` 真实 532,517,120 B 模型端到端。
5. `jobs/JOB-0024-model-download-and-update/contract.md`（本文）与 `verification.md`。