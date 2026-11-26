# perf-baseline 批次 W2 A/B 实测摘要

原始 JSONL 不入库（按用户决定留在 `.tmp/w2-*.jsonl`），这里是可复核的摘要。

## 机器与工具

| 项 | 值 |
| --- | --- |
| CPU | Intel(R) Core(TM) i5-14600KF（20 逻辑核） |
| 内存 | 31.8 GiB |
| 系统 | Microsoft Windows 11 专业版 10.0.26300 |
| rustc / cargo | 1.96.0（ac68faa20，30a34c682） |
| 仓库副本 | `E:\GitHub\我的项目\WorldCreation-main`（无 `.git`） |

## 输入规模与测量协议

- seed 1、`realistic_earth`、1,000 being、1,000 tick（combined 满跑）
- 逐系统/逐阶段 `--coverage-ticks 200`（47 + 5 次独立 run）
- 预热：**0**（recorder 不丢弃任何 tick，`first_100_mean_ms` 单独报告）
- 百分位：nearest-rank；重复：每个 profile 3 次，取中位数
- 两个 profile：`release`（cargo 默认）、`release-perf`（`inherits = "release"` + `lto = "fat"` + `codegen-units = 1`，见根 `Cargo.toml`）

## 结果（3 次运行的中位数）

| 指标 | release | release-perf | 变化 |
| --- | --- | --- | --- |
| combined mean ms/tick | 4.633 | 3.883 | −16.2% |
| combined p50 ms | 3.735 | 3.646 | −2.4% |
| combined p99 ms | 9.599 | 6.885 | −28.3% |
| combined max ms | 14.317 | 9.634 | −32.7% |
| 吞吐 tick/s | 215.8 | 257.5 | +19.3% |
| kernel baseline mean ms | 0.048 | 0.043 | −10.4% |

单次原始值（ms，combined）：

| profile | run | mean | p50 | p99 | max | first100 | last100 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| release | 1 | 4.633 | 3.735 | 9.599 | 14.229 | 3.121 | 8.423 |
| release | 2 | 4.871 | 3.897 | 12.290 | 14.653 | 3.693 | 8.684 |
| release | 3 | 3.956 | 3.712 | 7.363 | 14.317 | 3.162 | 4.966 |
| release-perf | 1 | 3.774 | 3.655 | 6.648 | 8.208 | 3.298 | 4.229 |
| release-perf | 2 | 3.883 | 3.634 | 6.885 | 9.634 | 3.270 | 4.179 |
| release-perf | 3 | 3.915 | 3.646 | 7.673 | 13.705 | 3.258 | 4.482 |

## 构建耗时

| profile | 首次构建 |
| --- | --- |
| release | 28.9 s |
| release-perf | 95.1 s（1m 34s） |

## 确定性

六次运行的 `state_hash.final` 全部为 `fa6fec4fd33688e566a091006ee30c4ab8014c69e03d10fbe280d96f730b8727`，
`tick_0` 全部为 `627d17f9a4b3faef39d38e070b973635ee3d9adea6ab1d653da5cfc4d1401791`。
**加 LTO 不改结果**，只改速度。

## 怎么读这些数

- **不宣称稳定胜出，但理由要说对**：release 的 mean 落在 3.956–4.871，release-perf 落在 3.774–3.915，
  **两者不重叠**（3.915 < 3.956）；反而是 p99 的区间**重叠**（release 7.363–12.290 对 release-perf 6.648–7.673）。
  所以正确的说法是：mean 侧六次运行分开了，但 **n=3、没有做显著性检验，且 release 侧 run 1 是冷启动离群值**
  （combined 4.633 ms，其余 3.774–3.956），不足以支撑"release-perf 更快"的结论；p99 侧则确实分不开。
  本节初稿把两者的重叠关系说反了，由 perf-baseline 批次 的独立复核（`audit.md` P5）指出后订正。
- **last100 / first100 的比值在两个 profile 里都大于 1**（release 2.7×、release-perf 1.3×），
  说明 tick 成本随人口与事件日志增长——这正是 docs/15 指出的 `advance_once` 全量克隆问题，
  也是 W3 的目标，本批不做。
- **p99 9.599 ms 对 40 ms 预算**，combined 场景在预算内；但这不是 C1（C1 要 10,000 轻量 + 100 高细节，`Being` 没有 LOD 字段）。

## 结论边界

- 这是**同机同输入的一次观测**，不是可外推的行业基线。
- `release-perf` 不进 `release`：`[profile.release]` 在本仓根本不存在（cargo 默认），JOB-0049 的逐字节可复现门禁依赖那个默认。
- 没有 perf-baseline 批次 之前的 release 数字可对照，因此**不声称「变快了多少」**，只报告两个 profile 在同一时刻的差值。

## 附：P7 —— `build.profile` 曾经分不出两档（已修，2026-11-26）

本批的 A/B 原始 JSONL 里，两侧的 `build.profile` 都写着 `"release"`。原因是 `report.rs` 的 `build_line` 只按 `cfg!(debug_assertions)` 二分，`--profile release-perf` 落进 release 那一支。

**这件事对本文表 36 的数字没有影响**（那些数字来自 `run-ab.ps1` 写出的文件名 `release-*.jsonl` / `release-perf-*.jsonl`，不是来自 JSONL 内部的标签），但它是一个真实缺陷：把两份报告交给第三方时，标签分不清哪份是 fat-LTO。

**试过但走不通的做法**：用 `build.rs` 把 Cargo 给构建脚本的 `PROFILE` 编进二进制。实测 Cargo 只给 `debug`/`release` 两个值，自定义 profile 落回继承的 `release`；`cargo test` 下它是 `debug` 而不是 `test`。这条路堵死，试验代码已删除。

**现在的做法**：读环境变量 `PERF_PROFILE`，调用方声明什么就记什么；没声明时退回 debug/release 两档（与旧行为一致，既有调用方零改动）。`run-ab.ps1` 的两侧已各自声明。实测：

```text
$env:PERF_PROFILE='release-perf'
cargo run --profile release-perf -p perf-baseline -- --beings 20 --ticks 20 --json
→ {"build":{"debug_assertions":false,"profile":"release-perf","real_numbers":true}}
```

代价写清楚：这是**调用方自报**的标签，不是从构建系统读到的客观事实。它防的是"两组数字写同一个标签"，不防撒谎。
