# JOB-0016-model-integrity 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **CAP-111 部分**（本批只交付本地模型文件校验与写前磁盘空间预检） |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 身份与判定

- job_id：JOB-0016-model-integrity（`CAP-111` 的第三批切片：本地校验与磁盘预检）
- 交付单元：`u-sidecar-hardening`（施工，被运行时截断，**未写本文件**）；复核与本文：主理人
- 工作树基线：HEAD 为 `d914f0a`，本批次改动**尚未提交**（提交后须把本节的基线换成提交号）
- 判定：**CAP-111 部分**。本批只交付了「本地模型文件校验」与「写前磁盘空间预检」两块确定性逻辑；下载、更新检查、断点续传、进度回调、多模型清单与卸载、UI 入口**均未交付**。
- CAP-110（sidecar 监督）：本 job 不改 supervisor 语义，判定不变（仍「部分」）。`crates/model-client/src/sidecar/handle.rs` 的 +64 行属于 JOB-0015（`process-guard` 进程树强杀），**不计入本 job**。

## 2. 交付物

| 文件 | 说明 |
| --- | --- |
| `crates/model-client/src/integrity.rs`（新增，24064 B） | `verify_model_file`、`hash_file_sha256`、`check_disk_space`、`ExpectedModelFile`、`ModelFileStatus`、`ModelFileReport`、`FileDigest`、`DiskSpaceReport`、`IntegrityError`，以及 12 个 `&'static str` wire 码常量 |
| `crates/model-client/tests/model_integrity.rs`（新增，17786 B） | 17 个测试（16 活跃 + 1 `#[ignore]` 的真实文件测量） |
| `crates/model-client/Cargo.toml` | 新增 `sha2 = "0.11"`、`fs4 = "0.13"` |
| `crates/model-client/src/lib.rs` | `pub mod integrity;` 与 re-export |
| `crates/model-client/tests/sidecar_spawn.rs` | flaky 修复（第 5 节） |

`docs/dependency-rules.json` **未修改**：`sha2`/`fs4` 是外部 crate，`boundary-check` 只约束 workspace 内部边与禁止技术。

## 3. 我复跑的门禁

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 集成测试（新目标） | `cargo test -p model-client --test model_integrity` | `16 passed; 0 failed; 1 ignored` in 0.17 s，exit 0 |
| 整 crate 测试 | `cargo test -p model-client --all-targets` | **111 passed / 0 failed / 3 ignored**，exit 0 |
| clippy | `cargo clippy -p model-client --all-targets --all-features -- -D warnings` | exit 0 |
| fmt | `cargo fmt --all` | exit 0（修掉施工单元留下的 `integrity.rs:404` 换行） |
| 真实文件测量 | `WC_MODEL_FILE=… cargo test -p model-client --test model_integrity -- --ignored --nocapture` | 见第 4 节 |

`crates/model-client` 现有 11 个测试目标；新增的 `model_integrity` 是其中之一（16 活跃 + 1 ignored）。整 crate 的 111 passed 含 JOB-0015 带来的既有目标，**不是本 job 单独的数字**。

## 4. 真实模型文件测量（我亲自跑）

```
$env:WC_MODEL_FILE='<legacy-repo>\apps\desktop\models\draft\_disabled_incompatible_Qwen3.5-0.8B-Q4_K_M.gguf'
cargo test -p model-client --test model_integrity -- --ignored --nocapture
```

```
MODEL-FILE path=<legacy-repo>\apps\desktop\models\draft\_disabled_incompatible_Qwen3.5-0.8B-Q4_K_M.gguf size_bytes=532517120 elapsed_ms=10797 sha256=bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517
MODEL-FILE verify_ms=15795
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 16 filtered out; finished in 26.59s
```

- 532,517,120 字节（508 MiB）在 **10,797 ms** 内流式哈希完（≈49 MB/s），并断言 `digest.size_bytes == metadata.len()`——这条断言正是「流在第一个缓冲区就停」的哨兵。
- 同一文件再按「size + sha256」校验一次耗时 **15,795 ms**（比单纯哈希多出约 5 s，是本机杀毒/缓存抖动，不是二次读盘的必然开销；未单独取证原因）。
- 该文件来自旧工程 `<legacy-repo>`，**不在本仓库、不在 CI**；CI 上此测试始终 `ignored`。

## 5. flaky 测试：根因与修复（本 job 的另一半）

原 `crates/model-client/tests/sidecar_spawn.rs:754` 的 `a_child_that_dies_while_the_probe_is_in_flight_is_not_ready` 在未改动的 HEAD 上约 1/8 失败。**根因不是测试写得松，是假服务器违反 HTTP 关闭语义**：

> 假服务器 `accept` 后不读请求，直接 sleep 1.5 s 再写 `HTTP/1.1 200 OK` 并**丢弃 socket**。此时接收缓冲区里仍有未读的 GET，Windows 对此**中止式关闭**（发 RST 而不是 FIN），RST 会丢弃对端「已收到但尚未读出」的数据。探测端逐字节读状态行，若 RST 在最后一个字节读出前到达，内核就丢掉已经交出去的 `HTTP/1.1 200 OK`，探测端据实报「没有 HTTP 状态行」，与测试断言的 not-ready 文案不符。

修复：先读完请求（`\r\n\r\n` 或 8 KiB 上限）再 sleep 与应答，使关闭成为优雅 FIN。修复后我连跑 **20 次 0 失败 / 37 s**：

```
RESULT failures=0 / 20 in 37s
```

同一次修复里我还修了**两个我自己发现的**真失败（不在原委派范围）：`drop_stops_the_child_without_a_panic` 与 `spawn_passes_a_model_path_with_a_space_as_one_argument` 都用 `SidecarConfig::new` 的默认端口 **18080**，而该端口被兄弟单元手工起的 `llama-server` 占着；`spawn` 拒绝它不能独占的端口，于是测试死于与自身目的无关的原因。按本文件既有惯例（`unused_loopback_port()`，见 `sidecar_spawn.rs:112`）各加一行 `config.port = unused_loopback_port();` 并写明理由。修后 `--test sidecar_spawn` 在**外部服务仍占着 18080** 的情况下 exit 0 / 9 passed / 1 ignored——这比在干净机器上绿更强。

## 6. 变异测试（我亲自跑，三条）

变异就地施加在 `crates/model-client/src/integrity.rs`（该 crate 是 workspace 成员，复制出去会脱离 workspace）。安全性靠：内存留原始字节 → 每条变异后立刻还原 → 全程比对 SHA-256。脚本 `<repo>\.tmp\mut-0016.py`，原始 `sha256=666329a449432daff2bc8b2b6759ac12a897640f1eed0371a30b24701a8fc2a6`（24064 B），结束时 `restored sha256=6663…fc2a6 identical=True`。

| # | 变异 | 结果 | 原始失败文本 |
| --- | --- | --- | --- |
| M1 | 读循环在第一个缓冲区后 `break`（只哈希前 1 MiB） | `exit=101`，15 passed / **1 failed** | `a_file_larger_than_one_read_buffer_is_hashed_completely` → `3 MiB must hash to the digest of all 3 MiB; hashing only the first buffer would give 631b84027d6b9e52b539c4e8373622d23032dfadc64d60af87339c9037e4f769`；`left: "631b8402…f769"` `right: "a1feacf0…4745"` |
| M2 | `CODE_HASH_MISMATCH` 的值改成 `"hash_mismatch_moved"` | `exit=101`，15 passed / **1 failed** | `the_wire_codes_are_stable` → `left: "hash_mismatch_moved"` `right: "hash_mismatch"` |
| M3 | `ModelFileStatus::SizeMismatch` 的 `wire_code()` 返回 `CODE_HASH_MISMATCH` | `exit=101`，14 passed / **2 failed** | `a_file_of_the_wrong_length_is_a_size_mismatch_and_is_not_hashed` → `left: "hash_mismatch"` `right: "size_mismatch"`；`the_wire_codes_are_stable` → 同上 |

M1 是这三条里最有价值的一条：它证明「大文件必须完整流式读完」不是靠注释承诺，而是有断言钉住。

**诚实记录的弱点**：M2/M3 打的是同一组 wire 码断言，属于「同一处逻辑的两面」，不是两个独立机制；磁盘空间预检（`check_disk_space`）我**没有**做变异——`a_directory_without_room_reports_the_shortfall` 用合成 `required_bytes` 触发短缺点，若把 `fs4::available_space` 换成常量，`query_error` 闭包会变成未使用而在 `-D warnings` 下构建失败（变异不成立），要真做需连闭包一起改，我没做。

## 7. 偏差与未验证

**偏差**（相对 `contract.md`）

1. 契约写「实测 508 MiB GGUF 的峰值工作集 5.6 MiB」，这条**我无法复核**：本 job 没有任何测量峰值内存的入口，那是一次性手工观察，未留可复跑脚本。我复跑到的只有「532,517,120 B / 10,797 ms」。
2. 契约称状态 `completed`；本文按 CAP-111 判**部分**，`completed` 只表示「本批切片做完」，不表示 CAP-111 已交付。
3. 契约把 flaky 修复归在本 job 名下（「同一委派任务的另一半」），我同意并入，但它改动的是 `tests/sidecar_spawn.rs`，不在契约的 Owned paths 清单里——已在本文件显式记录，不静默。
4. `fs4 0.13` 是契约允许的默认选择（`fs2` 已停维护）；本 crate `#![forbid(unsafe_code)]` + `#![deny(missing_docs)]`，自己 FFI 查磁盘不可能，此依赖无可替代。

**未验证**

- 下载 / 更新检查 / 断点续传 / 增量更新 / 进度回调：**完全没有**，`model-client` 里没有任何 HTTP 客户端调用点。
- 多模型清单、卸载、Ui 入口：无。
- 真实卷的磁盘预检：只有单元测试里的合成短缺点，**没有**任何一次「真实卷 free space 对得上」的取证（`Get-PSDrive` 的数字不是 crate 的返回值，不能混用）。
- 峰值内存：见偏差 1。
- 跨平台：只在 Windows 上跑过；`fs4` 在其它平台的可用空间语义未取证。
- 本批改动**尚未提交**，故本文数字不能由任何提交复现——这是当前批次整体欠账，提交后须回填提交号。
