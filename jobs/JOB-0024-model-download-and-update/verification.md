# JOB-0024-model-download-and-update 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（实现、测试、变异、文档全部交付）；CAP-111 仍 **部分（partial）** |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 身份与判定

- job_id：JOB-0024-model-download-and-update
- 施工单元：u-model-fetch（被 lead 委派；工作目录固定为 `D:\WorldCreation`，未使用 cwd `D:\NPC`）
- 日期：2026-11-17
- 判定：**completed**（本 job 的实现、测试、变异、文档全部交付）
- 对应 capability `CAP-111` 的判定：**部分（partial）——本 job 把缺口从「没有下载」缩到「有下载，但没有接线」。** 见第 8 节，逐条列出还缺什么。不把 CAP-111 判成「已交付」。
- 一句话结果：`ModelFetcher::fetch` 现在能把一个 `http(s)` URL 的字节流按 256 KiB 块写进目标旁的 `.part`，写前问磁盘、写完整文件校验、过了才原子改名；`.part` 存在时用 `Range` 续传，续传后仍整文件校验；另有 `decide_update` 的四路更新判定与 `FnMut(FetchProgress)` 进度回调；取消与停顿超时都保留可续传前缀。

## 2. 交付物

| 文件 | 性质 | 规模 |
|---|---|---|
| `crates/model-client/src/fetch.rs` | 新增实现模块（含 9 个内联单测） | 1629 行 / 66 KB |
| `crates/model-client/tests/model_fetch.rs` | 新增集成测试（回环假 HTTP 服务器） | 1266 行 / 48 KB / 24 个 `#[test]` |
| `crates/model-client/tests/model_fetch_real.rs` | 新增真实大文件 e2e（`#[ignore]`） | 444 行 / 16 KB / 1 个 `#[test]` |
| `crates/model-client/src/lib.rs` | 接线：`pub mod fetch;` + 15 个 re-export + 两条模块文档列表项（+9 行；工作区里同一文件另有 JOB-0016 留下的 `integrity` 接线 8 行，不是本 job 写的） | +17 行（`git diff --stat`），其中 fetch 相关 9 行 |
| `crates/model-client/Cargo.toml` | `reqwest` features 增加 `"blocking"` + 3 行注释；**未新增 external crate**（`process-guard`/`sha2`/`fs4` 三行是 JOB-0016 留下的未提交改动，不是本 job 加的） | 本 job 4 行 |
| `crates/model-client/src/integrity.rs` | 只改模块文档第 19–27 行一段已经过时的声明（原文说「没有下载/续传/更新判定/进度回调」） | 文档 4 行 |
| `jobs/JOB-0024-model-download-and-update/contract.md` | 契约 | 本目录 |
| `jobs/JOB-0024-model-download-and-update/verification.md` | 本文件 | 本目录 |

新增公开 API（全部有 doc 注释，crate 的 `#![deny(missing_docs)]` 保持原样）：

- 常量：`FETCH_CHUNK_BYTES`(256 KiB)、`DEFAULT_RESERVE_BYTES`(64 MiB)、`DEFAULT_STALL_TIMEOUT_MS`(60 s)、`PART_SUFFIX`(".part")
- 请求/限制：`FetchRequest::{new, part_path}`、`FetchLimits{max_bytes, stall_timeout, reserve_bytes}`
- 结果/进度：`FetchOutcome{target_path, final_size_bytes, sha256, resumed_from_bytes, bytes_transferred, reused_existing_file, elapsed, verify_elapsed}`、`FetchProgress{downloaded_bytes, total_bytes, resumed_from_bytes}`（`fraction_milli` / `is_complete`）
- 执行器：`ModelFetcher::{new, with_space_probe, fetch}`；磁盘预检注入点 `trait SpaceProbe` + `SystemSpaceProbe` + `FixedSpaceProbe`
- 更新判定：`decide_update`、`classify_report`、`UpdateDecision`、`UpdateVerdict`（4 个闭集码）
- 错误：`FetchError`（16 个变体，每个都有 `wire_code()`；`keeps_partial_file()` 说明哪个变体保留 `.part`）
- 工具：`part_path`、`validate_source_url`

新增 17 个闭集 wire 码（与 JOB-0016 的 11 个并存，互不复用字符串）：`invalid_url`、`unsupported_scheme`、`expectation_incomplete`、`client_build_failed`、`transport_failed`、`timeout`、`cancelled`、`byte_cap_exceeded`、`truncated`、`http_status`、`bad_content_range`、`io_failed`、`rename_failed`、`up_to_date`、`needs_download`、`size_mismatch_redownload`、`hash_mismatch_redownload`。（委派单与 JOB-0016 文档里说「12 个」，我实际数 `integrity.rs` 的 `pub const CODE_*` 是 **11** 个：`ok`/`missing`/`size_mismatch`/`hash_mismatch`/`no_expectation`/`invalid_expectation`/`not_a_file`/`read_failed`/`target_missing`/`space_query_failed`/`insufficient_space`。以代码为准记 11，本 job 没有改动它们。）

## 3. 我复跑的门禁

全部使用私有 target：`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-fetch'`（未使用 `.tmp\target-main`）。原始输出留在 `D:\WorldCreation\.tmp\evidence\`。

| 门禁 | 命令 | 结论 | 原始结论行 |
|---|---|---|---|
| 全量测试（基线，改动前） | `cargo test -p model-client --all-targets` | exit 0 | 每目标相加 **111 passed / 0 failed / 4 ignored** |
| 全量测试（交付后） | 同上 | exit 0 | 每目标相加 **144 passed / 0 failed / 5 ignored** |
| 编译 | `cargo check -p model-client` | exit 0 | `Finished dev profile [unoptimized + debuginfo] target(s) in 1.15s` |
| 格式 | `cargo fmt -p model-client -- --check` | exit 0 | 无输出 |
| Clippy | `cargo clippy -p model-client --all-targets -- -D warnings` | exit 0 | `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 3.56s` |
| rustdoc 链接 | `$env:RUSTDOCFLAGS='-D warnings'; cargo doc -p model-client --no-deps` | exit 0 | `Generated ...\doc\model_client\index.html` |
| 边界 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | exit 0 | `boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=416 violations=0` |

**关于 ignored 数的出入**：委派单写基线是「111 passed / 3 ignored」，我复跑 `test result` 逐行相加得到 **4**：`anthropic_real` 1、`model_integrity` 1、`real_model` 1、`sidecar_spawn` 1。以我实测为准，两行都记在下面（第 4 节贴了逐目标行）。交付后 5 = 4 + 新增的 `model_fetch_real` 1。

逐目标 `test result`（交付后，`D:\WorldCreation\.tmp\evidence\final-tests.txt`）：

```text
test result: ok. 14 passed; 0 failed; 0 ignored      (lib：含 fetch.rs 的 9 个内联单测)
test result: ok. 0 passed; 0 failed; 1 ignored       (anthropic_real)
test result: ok. 10 passed; 0 failed; 0 ignored      (anthropic_transport)
test result: ok. 20 passed; 0 failed; 0 ignored      (anthropic_wire)
test result: ok. 12 passed; 0 failed; 0 ignored      (http_transport)
test result: ok. 10 passed; 0 failed; 0 ignored      (mock_port)
test result: ok. 24 passed; 0 failed; 0 ignored      (model_fetch            ← 本 job 新增)
test result: ok. 0 passed; 0 failed; 1 ignored       (model_fetch_real       ← 本 job 新增)
test result: ok. 16 passed; 0 failed; 1 ignored      (model_integrity)
test result: ok. 0 passed; 0 failed; 1 ignored       (real_model)
test result: ok. 6 passed; 0 failed; 0 ignored       (sidecar_args)
test result: ok. 2 passed; 0 failed; 0 ignored       (sidecar_discover)
test result: ok. 9 passed; 0 failed; 1 ignored       (sidecar_spawn)
test result: ok. 21 passed; 0 failed; 0 ignored      (wire_functions)
```

基线（`D:\WorldCreation\.tmp\evidence\baseline-tests.txt`）逐目标：

```text
5 / 0(+1 ignored) / 10 / 20 / 12 / 10 / 16(+1 ignored) / 0(+1 ignored) / 6 / 2 / 9(+1 ignored) / 21
= 111 passed / 4 ignored
```

**磁盘空间**：`D:\WorldCreation\.tmp\target-fetch` 删除前 5077 个文件、2 047 677 313 B（1952.8 MiB）；删除后 `Test-Path` 为 False，D 盘可用空间 24 402.2 MiB → 26 217.2 MiB，**释放 1815 MiB**（文件字节与可用空间之差为簇/元数据开销）。证据目录 `D:\WorldCreation\.tmp\evidence\` 12 个文件 124 089 B 保留。

## 4. 行为覆盖（贴真实输出）

测试基础设施：`tests/model_fetch.rs` 自建 `TcpListener`，`bind("127.0.0.1:0")` 由内核分配端口（**无硬编码端口**；`unused_loopback_port()` 只用于构造「故意连不上」的地址）；应答前先把请求头读到 `\r\n\r\n`（规避 Windows「接收缓冲区有未读数据时关闭 socket 走 RST」的历史坑）；每个测试用 `Scratch` 临时目录，`Drop` 清理。

| # | 测试名 | 断言的要害 |
|---|---|---|
| 1 | `a_model_is_downloaded_verified_and_installed` | 2×256 KiB+777 B 下载；sha256 相符；无 `.part`；请求无 `Range`；`requests()==1`；再用 `verify_model_file` 复验 `is_ok` |
| 2 | `a_download_with_the_wrong_digest_is_refused_and_installs_nothing` | `hash_mismatch`；目标路径不存在；`.part` 已删 |
| 3 | `a_body_shorter_than_the_expected_size_is_reported_as_truncated` | `truncated`；`.part` 恰为已收到的 1500 B（可续传） |
| 4 | `a_body_longer_than_the_expected_size_stops_at_the_budget` | `byte_cap_exceeded`；`.part` 恰为期望的 1000 B，没把多出来的 2000 B 写进磁盘 |
| 5 | `a_server_status_that_is_not_a_body_is_reported` | 404 → `http_status` |
| 6 | `a_resumed_download_is_byte_identical_to_a_one_shot_download` | 同一份内容：一次性下载到 A；另起目标 seed 5000 B `.part` 后 206 续传到 B；**A 与 B 逐字节相同**；`resumed_from_bytes==5000`、`bytes_transferred==total-5000`；首个进度样本 == 5000 |
| 7 | `a_server_that_ignores_the_range_header_restarts_from_zero` | 服务器回 200 → `resumed_from_bytes==0`，从头下，最终内容正确 |
| 8 | `a_206_that_does_not_continue_where_the_part_ends_is_refused` | `Content-Range` 起点不符 → `bad_content_range`，且 `.part` 未被截断/污染 |
| 9 | `a_complete_part_file_is_installed_without_touching_the_network` | 长度已等于期望的 `.part` → 只校验不联网（`requests()==0`、`bytes_transferred==0`） |
| 10 | `a_part_file_that_is_too_long_is_discarded_and_refetched` | 超长期 `.part` 被丢弃，重下请求不带 `Range` |
| 11 | `cancelling_stops_the_transfer_and_leaves_a_resumable_prefix` | 回调里 fire `CancelToken` → `cancelled`；留下的前缀是内容的严格前缀；随后续传成功 |
| 12 | `a_byte_budget_stops_the_transfer_where_it_says` | `max_bytes=8000` → `byte_cap_exceeded`，`.part`==8000 B；随后续传成功 |
| 13 | `a_stalled_connection_times_out_and_keeps_the_prefix` | 服务器发 4000 B 后挂在 5 s；`stall_timeout=300 ms` → `timeout`，`elapsed<4 s`（宽松上界，不做精确断言）；前缀保留 |
| 14 | `a_full_disk_is_refused_before_the_first_request` | 注入 `FixedSpaceProbe::full` → `insufficient_space`；**`requests()==0`**；进度回调一次都没被调用；无 `.part` |
| 15 | `a_disk_with_just_enough_room_is_accepted` | 差 1 字节（10999/11000）也拒（`requests()==0`）；恰好够（11000）则成功——预检把余量算进去了 |
| 16 | `a_source_url_that_is_not_http_is_refused_before_anything_happens` | 表驱动：`""` / `"model.gguf"` / `"http://"` / 含空格 URL → `invalid_url`；`ftp://` / `file:///` → `unsupported_scheme`；同时断言纯函数 `validate_source_url` 也拒 |
| 17 | `a_download_without_a_digest_or_a_size_is_refused` | 只给 size 或只给 sha256 → `expectation_incomplete`，报文分别点名缺 sha256 / 缺 size |
| 18 | `a_failed_download_never_replaces_the_installed_model` | 旧模型已装；服务器发长度正确但内容错误；`hash_mismatch`；**目标文件仍逐字节等于旧模型**；`.part` 已删 |
| 19 | `calling_fetch_twice_installs_the_model_once` | 二次调用（连不上的 URL）→ `reused_existing_file==true`、`bytes_transferred==0` |
| 20 | `a_leftover_part_file_is_cleaned_up_when_the_target_already_verifies` | 目标已就绪时顺手删掉遗留 `.part`，不留垃圾 |
| 21 | `the_four_update_verdicts_follow_the_manifest` | 缺失→`needs_download`；完好→`up_to_date`；同长错内容→`hash_mismatch_redownload`；长度不符→`size_mismatch_redownload`；并用 `classify_report` 对同一报告复核一致 |
| 22 | `the_update_decision_reports_how_much_a_resume_would_keep` | `partial_bytes` 报出 2500（可省多少）；超长期 `.part` 报 0（反正要丢） |
| 23 | `an_update_decision_refuses_an_expectation_it_cannot_use` | 空期望→`no_expectation`；坏摘要→`invalid_expectation` |
| 24 | `a_decision_and_a_fetch_agree_about_what_is_installed` | `decide_update` 判 `up_to_date`，其 `report.measured_sha256`、`FetchOutcome.sha256`、`hash_file_sha256` 三处相同 |

`fetch.rs` 内联单测 9 个（全部 0.00 s，无网络、无 sleep），名字即契约：

```text
fetch::tests::a_part_file_keeps_the_whole_name
fetch::tests::the_four_update_verdicts_are_a_table
fetch::tests::a_progress_fraction_is_clamped_and_handles_an_empty_file
fetch::tests::the_default_limits_stop_at_the_declared_size_and_do_not_stall_forever
fetch::tests::a_url_must_be_absolute_http_or_https
fetch::tests::an_incomplete_expectation_names_the_missing_half
fetch::tests::every_fetch_wire_code_is_distinct_and_stable
fetch::tests::only_a_failed_verification_gives_up_the_partial_file
fetch::tests::the_working_directory_of_a_bare_file_name_is_the_current_one
```

分别钉住：`.part` 命名不吞正式扩展名；`classify_report` 的四种输入→四种 verdict；`fraction_milli` 在 0 字节与完成时的取值；默认限制（上限=声明大小、停顿超时有上界）；`validate_source_url` 的 http(s) 白名单；缺一半期望时的报文点名缺哪半；17 个新 wire 码两两不同且与 JOB-0016 的 12 个不撞；`keeps_partial_file()` 真值表（只有校验失败放弃 `.part`）；裸文件名的父目录解析。

### 真实 532 MB 模型端到端（`#[ignore]`）

命令（显式给环境变量，测试本身在没给变量时会 panic 并说清楚要什么）：

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-fetch'
$env:WC_MODEL_FILE='D:\NPC\apps\desktop\models\draft\_disabled_incompatible_Qwen3.5-0.8B-Q4_K_M.gguf'
cargo test -p model-client --test model_fetch_real -- --ignored --nocapture
```

真实输出（总 30.77 s）：

```text
real-fetch: size 532517120 bytes, sha256 bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517
real-fetch: one-shot 532517120 bytes, transfer 2.1 s (239.7 MiB/s), verify 8.9 s, wall 11.0 s
real-fetch: resumed from 8388608 bytes, pulled 524128512 bytes, transfer 3.1 s (159.4 MiB/s), verify 8.2 s, wall 11.3 s
real-fetch: byte-identical comparison of 532517120 bytes finished in 0.4 s
real-fetch: one-shot reported 2438 progress samples, last 532517120 of 532517120 bytes
real-fetch: resumed reported 2593 progress samples, last 532517120 of 532517120 bytes
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

这条测试做三件事：把 532 517 120 B 的真模型通过回环 http 完整下载一次并整文件校验（sha256 与 JOB-0016 记录的 `bd2587…c517` 相符）；seed 8 MiB 前缀后用 `Range` 续传，剩余 524 128 512 B；把两份结果按块逐字节比较（`first_difference == None`）。耗时与速率随机器状态浮动，不是断言目标。

**内存峰值论证**：整个传输只有一块 `vec![0_u8; FETCH_CHUNK_BYTES]`（256 KiB）的读缓冲；`BodySink::pump` 复用这一块直到连接结束，从不 `read_to_end`、不 `Vec` 累积 body；校验阶段用 JOB-0016 的 `HASH_BUFFER_BYTES`（1 MiB）单缓冲。所以峰值 ≈ 256 KiB + 1 MiB + reqwest/hyper 自身的定长缓冲（不受文件大小影响），与 532 MB 还是 40 GB 无关。532 MB 的真实下载能在默认进程栈/堆下跑完，本身就是这条推理的实测支点。

## 5. 变异表

方法：把 `crates/model-client/src/fetch.rs` 的完好副本存成 `D:\WorldCreation\.tmp\evidence\fetch.rs.pristine`，每条变异只改一处 → 跑测试 → 记录原始失败文本 → `Copy-Item` 还原 → 复核 sha256 → 刷 `LastWriteTime`（`Copy-Item` 保留旧 mtime 会让 cargo 认为没变 → 假绿）→ `cargo clean -p model-client`（避免链到过期 rlib 假红，单次清掉 580 files/178.9 MiB）→ 确认输出里有 `Compiling model-client` 再继续。

**关于两代快照的 sha256**：M1–M5 全部是对 `sha256=79EB833357DD860EE6E9B08D0189B6F8DDB6758EF632A924E2E7435E8F306663`（66 092 B）这一版跑的。变异跑完后为过 `cargo doc -D warnings`，把 `fetch.rs` 模块文档里两处冗余 intra-doc link（`[`integrity`](crate::integrity)` → `[`integrity`]`）改掉——**只改了两行 `//!` 注释，一行代码都没动**——再把快照刷新为 `sha256=26381C5259D5A3F6C6131F0A984B025E67D6DB668C037E8A642C9D4FCF75D534`（66 056 B，1629 行）。刷新后重跑：`cargo check` exit 0、`cargo fmt --check` exit 0、`clippy -D warnings` exit 0、`cargo doc -D warnings` exit 0、全量测试 144 passed / 5 ignored。所以变异结论对最终代码有效，两代之间的差异是文档注释而非行为。

| # | 变异（故意的错误） | 结果 | 抓它的测试 |
|---|---|---|---|
| M1 | **校验失败也把 `.part` 改名成正式文件**（`if !report.is_ok() { remove_part(&part)?; return Err(...) }` 的整个函数体换成一句注释，等于「坏字节照装」） | **红**：`FAILED. 22 passed; 2 failed` | `a_download_with_the_wrong_digest_is_refused_and_installs_nothing`、`a_failed_download_never_replaces_the_installed_model` |
| M2 | 不发 `Range` 头（续传静默退化成从头重下） | **红**：`FAILED. 20 passed; 4 failed` | `a_resumed_download_is_byte_identical_to_a_one_shot_download`、`a_server_that_ignores_the_range_header_restarts_from_zero`、`cancelling_stops_the_transfer_and_leaves_a_resumable_prefix`、`a_byte_budget_stops_the_transfer_where_it_says` |
| M3 | 磁盘预检失效（`if !space.enough()` 加上一个永假条件 `&& space.available_bytes == u64::MAX`） | **红**：`FAILED. 22 passed; 2 failed` | `a_full_disk_is_refused_before_the_first_request`、`a_disk_with_just_enough_room_is_accepted` |
| M4 | 只校验大小、把 sha256 丢掉（`ExpectedModelFile::of_size_and_sha256(...)` → `of_size(...)`） | **红**：`FAILED. 22 passed; 2 failed` | `a_download_with_the_wrong_digest_is_refused_and_installs_nothing`、`a_failed_download_never_replaces_the_installed_model` |
| M5 | 删掉 install 之后的末尾进度通知 | **存活**：`ok. 24 passed` | 无（见下，属预期存活） |

### M1 原始失败文本（必备的作弊式改动）

```text
thread 'a_download_with_the_wrong_digest_is_refused_and_installs_nothing' (34152) panicked at crates\model-client\tests\model_fetch.rs:474:25:
a digest that does not match must be refused: FetchOutcome { target_path: "C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\model-fetch-22252-bad-digest-7\\model.gguf", final_size_bytes: 9000, sha256: "d88efb8c549883b94818026b3689dd5d539e0c79404537169ee172a1a0b34d9f", resumed_from_bytes: 0, bytes_transferred: 9000, reused_existing_file: false, elapsed: 2.1338ms, verify_elapsed: 8.2047ms }
thread 'a_failed_download_never_replaces_the_installed_model' (17192) panicked at crates\model-client\tests\model_fetch.rs:1059:25:
the update's bytes do not verify: FetchOutcome { target_path: "C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\model-fetch-22252-keep-old-12\\model.gguf", final_size_bytes: 8000, sha256: "2a12ca7c21be2618fd40ac01403cca0c1fc3a7162ec399ee88583120247b33c7", resumed_from_bytes: 0, bytes_transferred: 8000, reused_existing_file: false, elapsed: 4.5513ms, verify_elapsed: 8.2078ms }
test result: FAILED. 22 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
```

读法：本该拿到 `Err(hash_mismatch)`，实际拿到 `Ok(FetchOutcome)`——坏字节被当成安装成功。第二条更狠：它同时证明「正式路径被坏内容覆盖」这件事被测试抓住了（旧 3000 B 模型被 8000 B 的坏内容替换）。

### M2 原始失败文本

```text
thread '<unnamed>' (1552) panicked at crates\model-client\tests\model_fetch.rs:661:9:
assertion `left == right` failed: the resume was requested
  left: None
 right: Some(3000)
thread 'a_resumed_download_is_byte_identical_to_a_one_shot_download' (32436) panicked at crates\model-client\tests\model_fetch.rs:619:27:
the resumed download succeeds: TransportFailed { url: "http://127.0.0.1:59504/model.gguf", received_bytes: 5000, detail: "error sending request for url (http://127.0.0.1:59504/model.gguf)" }
thread 'a_byte_budget_stops_the_transfer_where_it_says' (24104) panicked at crates\model-client\tests\model_fetch.rs:849:10:
the rest downloads: TransportFailed { url: "http://127.0.0.1:59467/model.gguf", received_bytes: 8000, detail: "error sending request for url (http://127.0.0.1:59467/model.gguf)" }
test result: FAILED. 20 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out
```

`left: None / right: Some(3000)` 正是「假服务器没看到 `Range: bytes=3000-`」的直接证据。

### M3 原始失败文本

```text
thread 'a_disk_with_just_enough_room_is_accepted' (22988) panicked at crates\model-client\tests\model_fetch.rs:953:17:
one byte short is short: FetchOutcome { target_path: "C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\model-fetch-27316-just-enough-6\\model.gguf", final_size_bytes: 10000, sha256: "21086e5ca95bd802dd9da2f33e74258d838c3f4821d9aec7fd90824cdfd2169b", resumed_from_bytes: 0, bytes_transferred: 10000, reused_existing_file: false, elapsed: 5.7137ms, verify_elapsed: 7.6908ms }
thread 'a_full_disk_is_refused_before_the_first_request' (15572) panicked at crates\model-client\tests\model_fetch.rs:918:5:
assertion `left == right` failed: the request for http://127.0.0.1:56193/model.gguf failed after 0 bytes: error sending request for url (http://127.0.0.1:56193/model.gguf)
  left: "transport_failed"
 right: "insufficient_space"
test result: FAILED. 22 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
```

`left: "transport_failed"` 说明预检失效后调用方**已经发出了网络请求**——磁盘不足本该在开 socket 之前就拦住。

### M4 原始失败文本

```text
thread 'a_download_with_the_wrong_digest_is_refused_and_installs_nothing' (19712) panicked at crates\model-client\tests\model_fetch.rs:474:25:
a digest that does not match must be refused: FetchOutcome { target_path: "C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\model-fetch-25768-bad-digest-10\\model.gguf", final_size_bytes: 9000, sha256: "f4ceb4a868d2b8e27205f07ddd506f0f3d4a72092eb8698ea195354e1a677922", resumed_from_bytes: 0, bytes_transferred: 9000, reused_existing_file: false, elapsed: 4.2344ms, verify_elapsed: 449.1µs }
thread 'a_failed_download_never_replaces_the_installed_model' (28052) panicked at crates\model-client\tests\model_fetch.rs:1059:25:
the update's bytes do not verify: FetchOutcome { target_path: "C:\\Users\\ADMINI~1\\AppData\\Local\\Temp\\model-fetch-25768-keep-old-12\\model.gguf", final_size_bytes: 8000, sha256: "e4fac0a46e871b3eb41166d540d241e0b58395bc7ef70bbe44b583f52c3aeb5b", resumed_from_bytes: 0, bytes_transferred: 8000, reused_existing_file: false, elapsed: 2.7776ms, verify_elapsed: 166.2µs }
test result: FAILED. 22 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out
```

旁证：`verify_elapsed` 从正常的 ~8 ms（9000 B 也要走一遍 sha256 的启动成本）掉到 166–449 µs，正是「这一次根本没算摘要」的指纹。

### M5 为什么存活（诚实结论）

删掉 install 之后那条 `on_progress(FetchProgress { downloaded_bytes: expected_bytes, ... })` 后 `test result: ok. 24 passed`（`D:\WorldCreation\.tmp\evidence\mut-5-survivor.txt`）。原因：`BodySink::pump` 在 body 写完时已经发过一次 `downloaded_bytes == already_bytes + transferred == total` 的样本，install 之后这条在数值上与它完全重复，属于**冗余通知**；没有任何调用方能观察到差异，所以没有测试能杀死它。

结论：这是变异分析**发现的冗余**，不是缺陷，也不是测试漏洞的借口——它说明「进度到达 100%」的契约由 `pump` 保证，install 之后那条只是双保险。保留它（不删）是因为真实 UI 可能在 install 完成后才注册回调；把这条写在这里，比悄悄删掉更诚实。

## 6. 偏差

1. **同步 blocking API，不是 async**。`ModelFetcher::fetch` 是同步函数，内部用 `reqwest::blocking`。理由：下载是顺序 IO + 同步进度回调 + 同步校验，一条线程线性走完就没有「校验前被改名」的竞态。**代价**：必须在普通 OS 线程里调用；在 tokio 运行时内直接调用会命中 reqwest 的 `debug_assert`（`Runtime::enter()`）而 panic，正确用法是 `tokio::task::spawn_blocking`。这条写进了 `fetch.rs` 与 `ModelFetcher::fetch` 的文档注释。全仓目前没有调用点，所以没有真实的 async 调用者被这个约束坑到。
2. **https 只在生产路径支持，测试只覆盖回环 http**。客户端是 `reqwest` + `rustls-tls`，`validate_source_url` 接受 `http` 与 `https`；但所有测试都打 `127.0.0.1` 的明文 http。理由：测试不许访问公网，本地起一个受信任证书的 TLS 服务器需要额外依赖与证书生成，收益不抵成本。因此**https 的握手、证书校验、TLS 下的 `Range` 续传都没有被测试覆盖**，只在代码路径上成立。
3. **`VerificationFailed` 的 `size_mismatch` 分支在端到端上不可达**。流水线在 `verify_model_file` 之前先做了一次「流后长度判定」：`received_total < expected_bytes` 直接返回 `truncated`（避免对已知短文件白跑一遍 sha256，也避免依赖 hyper 把早断映射成什么）。所以「长度不符」在 fetch 层总是变成 `truncated` 或 `byte_cap_exceeded`，`VerificationFailed{size_mismatch}` 只可能由「磁盘上已有文件」路径或其它调用方触发。这条分支由 `classify_report` 的表驱动单测钉住，**没有**端到端用例。
4. **坏 `.part` 选择删除而不是保留**。理由见 contract §5.2：损坏前缀会污染之后每一次续传。代价是「失败后想诊断坏字节」的人拿不到现场；换来的是重试必定自愈。`FetchError::keeps_partial_file()` 把这条策略变成可测试的公开契约。
5. **没做总超时（wall-clock deadline）**。做了「停顿超时」（`stall_timeout`，reqwest 每次 read 的 io deadline）与「字节上限」（`max_bytes`）。理由：总超时对「532 MB 在慢网上下 2 小时」这种合法场景是错的，而停顿超时正好表达「连接还活着就继续，卡住就放弃」；且总超时要靠时钟推进，容易把 flaky 引进测试。委派单允许「二者之一」，这里交付两项（停顿超时 + 字节上限），**明确没做**总超时。
6. **进度回调是 `&mut dyn FnMut`，不是 `Send`/跨线程队列**。回调在下下载线程上同步执行，所以回调里不要做阻塞操作（会拖慢传输）。没有「回调溢出时丢样本」的机制：每 256 KiB 一个样本，532 MB 实测 2438 个样本。
7. **更新判定只回答「要不要下」，不回答「从哪个源下」**。`UpdateDecision` 不带 URL 列表，多源/镜像/回滚不在本批。
8. **`decide_update` 会读整个文件算 sha256**（当大小相符时），532 MB 约 8–11 s。这是 JOB-0016 既有语义，本 job 没改；不想每次启动都付这个成本的调用方应先把报告缓存起来（缓存在本批未做）。
9. **`elapsed` 不含校验耗时**。实测发现原实现把 verify 也算进 `elapsed`，导致「wall 11.0 s = transfer 2.1 s + verify 8.9 s」这样的自相矛盾。已改为 `elapsed` = 开始到 body 落盘（排除校验与磁盘预检），`verify_elapsed` = 本调用实际跑的哈希耗时；零传输路径（已就绪 / 完整 `.part` 直接安装）两者都为 0。这是实现中途修的一处语义 bug，记录在此以免被当成「文档与代码不一致」。

## 7. 未验证与风险

1. **https**：见 §6.2。握手/证书/TLS 下续传全未覆盖。
2. **真实公网行为**：没有覆盖真实 CDN 的 `Range` 语义差异、`Content-Range` 格式变体（如 `bytes */total`、多段 `multipart/byteranges`）、`Transfer-Encoding: chunked` 不带 `Content-Length` 的响应。本地假服务器只发单段、定长。代码对「无 `Content-Length`」的处理是「读到 EOF 或到期望长度为止」，但**没有测试**钉住 chunked 编码。
3. **代理 / 认证 / 重定向**：没做也没测。reqwest 默认跟随重定向（最多 10 跳），跨源重定向时 `Range` 语义可能变；本批没有专门断言。
4. **多源镜像 / 测速选源 / 断点元数据持久化**（ETag、Last-Modified、分块表）：全未做。当前续传只依赖 `.part` 的字节长度，如果远端文件在两次尝试之间被替换成另一个版本，续传会拼出「半新半旧」的文件——**整文件 sha256 校验是唯一的防线**，它会拒掉这种拼接（返回 `hash_mismatch` 并删掉 `.part`），但用户会看到「下到 90% 又从头开始」。这是已知的可用性缺口，不是正确性缺口。
5. **超大文件（>4 GiB）**：所有长度都是 `u64`，真实测试只到 532 MB。没有在 4 GiB 边界上验证（也没有那个模型可用）。
6. **并发**：两个进程同时对同一目标路径 fetch 没有加锁。两个进程会各自写同一个 `.part`（`File::create` 截断 + 追加语义交错）→ 结果会被校验拒掉（不会装成坏模型），但会互相拖慢/互相破坏进度。没有测试，也没有锁文件；调用方需保证单写者。
7. **取消的粒度**：`CancelToken` 在块与块之间检查，所以最坏要等一个 256 KiB 块的读超时（`stall_timeout`，默认 60 s）才响应取消。想更快就要把 socket 读超时调小，这会让慢网误判——本批不调。
8. **`tests/model_fetch_real.rs` 依赖外部模型文件**：没设 `WC_MODEL_FILE`/`WORLDCREATION_MODEL_GGUF` 时它会 panic 并提示，属于 `#[ignore]`，CI 默认不跑。实测耗时 30.77 s（含两遍 sha256 与逐字节比较），随机器浮动。

## 8. 判定

**JOB-0024：completed。** 委派单列的 5 项功能要求逐条落地：①下载器（流式 256 KiB、磁盘预检、完成后 size+sha256 校验、通过才原子改名、失败删坏文件+稳定码）②断点续传（`Range`、206 续 / 200 从头、续传后整文件校验）③更新判定（4 个闭集码 + 纯函数 `classify_report`）④进度回调（`FnMut(FetchProgress)`，单调且末值为总长）⑤取消 + 停顿超时 + 字节上限（总超时未做，已在 §6.5 说明）。4 条真变异全部真红（含必备的「校验失败也改名」），1 条预期存活并解释了原因。四道门禁 + rustdoc 全绿。

**CAP-111：仍判「部分」。** 现在缺的**不是**下载能力，而是把下载接进系统的那两段：

- **缺 A：自动更新服务器的接线。** 没有「从哪拿清单」的实现——没有 manifest 拉取/解析、没有检查频率与后台轮询、没有「新版本可用」的状态上报给 app-api/UI。`decide_update` 只回答「这份本地文件 vs 这份期望」要不要重下，期望本身从哪来（谁写、谁签名、谁缓存）本批没碰。
- **缺 B：侧边车真正调用它。** `crates/model-client` 内部（`sidecar` 模块）在启动 `llama-server` 前仍然只做「路径存在就启动」，没有在缺模型/模型过期时调 `ModelFetcher::fetch`。全仓 `verify_model_file` / `decide_update` / `fetch` 的调用点仍然是**测试**，不是生产路径。这是本 job 写作用域（禁改 `apps/**`、`crates/app-api/**`、`crates/agent-runtime/**`）决定的，不能在这里补。
- **缺 C（较小）：UI 进度条接线。** `FetchProgress` 有了，但没有 IPC 命令把它送到前端；`apps/**` 不在写作用域。

所以 CAP-111 的正确状态是「下载/续传/更新判定这一层已交付且被测试钉住；上层接线未做」，即**部分**，比 JOB-0016 时的「有校验、无下载」前进了一大步，但不是已交付。

## 9. 结论

- 取文件通道的关键不变量全部有测试兜底：**只有校验通过的字节才可能拿到正式文件名**（M1 证明这条被抓住）；**磁盘不足时一个网络请求都不发**（M3）；**续传必须真的用 `Range`**（M2）；**摘要必须真的被比对**（M4）。
- 最值得记住的一条工程结论：**「校验失败也改名」这种作弊式改动，必须有一条测试专门盯「正式路径不变」**，否则 `Ok(...)` 一返回，所有只看返回值的测试都会绿。
- 第二条：**变异还原后必须 `cargo clean -p model-client` 并刷 mtime**，否则旧 rlib 或旧 mtime 会制造假红/假绿；本 job 每条变异都走了这套复位流程并复核了 pristine 的 sha256。
- 第三条：**Windows 上「接收缓冲区还有未读数据就 close」会 RST**，假服务器必须先读完请求头再应答；这条坑在写假服务器时先踩过了（`read_request` 读到 `\r\n\r\n` 为止）。
- 未交付的部分（自动更新服务器、侧边车调用、UI 接线）**明确留给后续 job**，没有在本文件里含糊成「基本完成」。

## 附：证据文件

`D:\WorldCreation\.tmp\evidence\`

| 文件 | 内容 |
|---|---|
| `baseline-tests.txt` | 改动前全量测试逐目标 `test result`（111 passed / 4 ignored） |
| `final-tests.txt` | 交付后全量测试逐目标 `test result`（144 passed / 5 ignored） |
| `fmt.txt` / `clippy.txt` / `boundary.txt` / `doc.txt` | 四道门禁 + rustdoc 的原始输出 |
| `mut-1.txt` … `mut-4.txt` | 4 条真变异的完整 cargo 输出 |
| `mut-5-survivor.txt` | 预期存活变异的输出 |
| `fetch.rs.pristine` | 变异用的完好副本（sha256 `26381C52…F75D534`） |