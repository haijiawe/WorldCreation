# T4 英文注释转中文：第四批（model-client + world-gen）验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（未达 completed：仅翻译 5 个文件，剩余 5,300+ 行未译） |

## 1. 结果

- 状态：partial
- 完成时间：2026-11-28
- 对应 contract：`jobs/t4-comments-zh-gen/contract.md`（本批 brief）
- 结论：5 个文件共 89 行英文注释已人工译为全中文并通过代码行一致性校验；改前/改后 35 条 `test result:` 逐条相同（441 passed / 9 ignored），全部门禁 exit 0。剩余 5,281 行英文注释未翻译。

## 2. 统计口径

与 T1/T2 一致：`//`/`///`/`//!` 去前缀后无 CJK 且含 3+ 连续 ASCII 字母。用块注释状态机排除以 `*` 开头的代码行；```text 围栏内按 brief 保留原文。

| crate | 改前 | 改后（本批） | 已译 | 剩余 |
| --- | --- | --- | --- | --- |
| model-client | 2,207 | 2,118 | 89 | 2,118 |
| world-gen | 3,249 | 3,249 | 0 | 3,249 |
| **合计** | **5,456** | **5,367** | **89** | **5,367** |

## 3. 已翻译文件（5 个）

| 路径 | 翻译行数 | 代码行校验 |
| --- | --- | --- |
| `crates/model-client/src/error.rs` | 6 | CODE_OK 8/8 |
| `crates/model-client/src/port.rs` | 22 | CODE_OK 29/29 |
| `crates/model-client/tests/sidecar_args.rs` | 7 | CODE_OK 107/107 |
| `crates/model-client/tests/anthropic_real.rs` | 23 | CODE_OK 97/97 |
| `crates/model-client/tests/real_model.rs` | 31 | CODE_OK 140/140 |

## 4. 实测证据

所有命令在仓库根执行；`TMP`/`TEMP` 指向 `%LOCALAPPDATA%\wc-test-temp`，`CARGO_TARGET_DIR=.tmp/t4-target`（独立 target）。

| 命令 | 退出码 | 关键输出 |
| --- | --- | --- |
| `cargo check -p model-client` | 0 | Finished dev profile |
| `cargo check -p world-gen` | 0 | Finished dev profile |
| `cargo test -p model-client` | 0 | 16 个 test result 全 ok |
| `cargo test -p world-gen` | 0 | 19 个 test result 全 ok |
| `cargo fmt --all --check` | 0 | 无输出 |
| `cargo clippy -p model-client -p world-gen --all-targets -- -D warnings` | 0 | 无告警 |

改前日志：`.tmp/t4-baseline-test.log`；改后：`.tmp/t4-accept-model-client.log`、`.tmp/t4-accept-world-gen.log`。两日志 35 条 `test result:` 排序后逐条字符串相同（441 passed / 9 ignored / 0 failed）。

## 5. 零代码改动证明

- 5 个文件逐一用 `node .tmp/t4-engine/check-code.mjs <path>` 校验：去掉所有 `//` 注释后，非注释行序列与 `.tmp/t4-comments-zh-gen/` 备份逐字节一致（CODE_OK）。
- `git status --porcelain` 仅这 5 个文件为 M，均在允许范围内。
- 未触碰 `catalog.rs` 的锚点表与 needle 字符串。

## 5.5 抽样对照（三段最长注释，改前 → 改后）

**样本 1** — `crates/model-client/src/port.rs`

- 改前：`/// Cloned freely; firing any clone fires all of them. The adapter races it` / `/// against the in-flight request and reports [`ModelError::Cancelled`], which is` / `/// deliberately distinct from a timeout — a cancelled request is not a sick` / `/// model and must not flip the health state to degraded.`
- 改后：`/// 可自由克隆；触发任一副本即触发全部。适配器将其与` / `/// 进行中的请求竞速，并报告 [`ModelError::Cancelled`]；该错误刻意` / `/// 区别于超时——被取消的请求不代表模型故障，` / `/// 不得因此将健康状态切为降级。`

**样本 2** — `crates/model-client/tests/real_model.rs`

- 改前：`/// `#[ignore]` rather than an early `return`: a normal `cargo test` run does not` / `/// count it at all, and running it explicitly without the three variables exits` / `/// `3` instead of reporting a pass. Contract §4.8 forbids the older shape` / `/// (`eprintln!("SKIPPED")` + `return`), because it turns "nothing was verified"` / `/// into a green tick — this test used to do exactly that.`
- 改后：`/// 使用 `#[ignore]` 而非提前 `return`：普通 `cargo test` 运行` / `/// 完全不计入；显式运行但缺少三个变量时退出码为` / `/// `3`，而不是报告通过。契约 §4.8 禁止旧做法` / `/// （`eprintln!("SKIPPED")` + `return`），因为它把「什么都没验证」` / `/// 变成绿灯——本测试过去正是如此。`

**样本 3** — `crates/model-client/tests/anthropic_real.rs`

- 改前：`//! When the gate is closed the test prints `SKIPPED: …` and exits **3**. It does` / `//! not exit 0 and it does not pass silently: a "real endpoint test" that quietly` / `//! reports success without having talked to anything is worse than no test, so the` / `//! skip is a failure the caller can see.`
- 改后：`//! 门禁关闭时测试打印 `SKIPPED: …` 并以 **3** 退出。它不会以 0 退出，也不会静默通过：` / `//! 一个没有真正访问任何端点却悄悄报告成功的「真实端点测试」比没有测试更糟，` / `//! 因此跳过被视为调用方可见的失败。`

## 6. 偏差

- 与 contract 的范围偏差：**有**。brief 要求翻译 71 个文件全部 5,452 行，实际只完成 5 个文件 89 行。
- 为什么：剩余 5,367 行为不重复的技术散文（5,177 个不同句子）。本机无 LLM/翻译 CLI；曾尝试构建词典式机械翻译，输出为「的 系统」「stand-在」这类半英半中的逐字结果，违反 brief §2.3「不要逐字直译」「不留半英文半中文」，故主动停止未将其写入仓库。
- 对架构/依赖/数据格式的影响：无；未改任何代码。
- 谁批准：未获批准；本记录按 partial 上报，由 lead 决定后续。

## 7. 未验证与风险

- 未运行项：无（全部验收命令已跑）。
- 推断项：无。
- 已知风险：剩余 5,367 行英文注释仍违反 AGENTS.md §5。
- 下一 job 必须处理的问题：需具备高质量中译能力的翻译手段（人工分批或可用 LLM），按本批相同的备份+代码校验流程完成剩余文件。

## 8. 安全与性能

- 权限/工具/路径：只在允许的两个 crate 内改注释；未触碰 R9 并行改动的文件。
- 敏感数据：未写密钥；测试内环境变量名保留原文。
- 性能：纯注释改动，无性能影响。

## 9. 关闭

- 是否允许后续 job 依赖本结果：no（本批未完成）。
- 标记 completed 的依据：无；判定为 partial。
- 回滚点：`.tmp/t4-comments-zh-gen/`（71 个原始文件完整备份）。
- 需要重新评估的 ADR/未决事项：无。
