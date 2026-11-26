# W3 归因批次 — W3 全量克隆重构的前置测量（决策依据）

| 项 | 值 |
| --- | --- |
| 类型 | 测量 / 只读分析，**不改生产代码** |
| 上位要求 | `docs/15-performance-and-docs-handoff.md` §6（第 158–187 行） |
| 产物 | `tests/performance/src/bin/clone-bench.rs` + 本目录 `verification.md` + `evidence/**` |

## 1. 目标

为 W3（`advance_once` 全量克隆重构）产出**可以据此做决定**的数据，不做实现：

1. 微基准：1,000 / 10,000 being 下 `WorldState::clone()` 的耗时与内存；
2. 拆分归因：12 个字段各自贡献多少 clone 时间与多少字节，热点到底在哪；
3. 回滚语义：三个候选方案各自怎么满足「系统失败时调用方状态不变」。

## 2. 边界

允许创建/修改：

```text
tests/performance/src/bin/clone-bench.rs
jobs/w3-clone-attribution/contract.md
jobs/w3-clone-attribution/verification.md
jobs/w3-clone-attribution/evidence/**
```

禁止修改（一个字节都不动）：`crates/**`、`docs/**`、`tests/performance/src/` 下既有文件、
`tests/kernel-vectors/**`、`tests/world-golden/**`、`tests/population/**`、根 `Cargo.toml`、
`justfile`、`packages/**`、`apps/**`。不新增任何 crate 依赖。

`tests/performance/Cargo.toml` **未改动**：Cargo 自动发现 `src/bin/clone-bench.rs`，
不需要显式 `[[bin]]`。

## 3. 约束

- 世界必须用 `perf_baseline::world::build`（出货生成路径），不得另写生成逻辑；
- 事件日志必须用 `world_sim::advance_once` + `default_registry()` 养长；
- 预热 ≥3 次、正式样本 ≥20 次，nearest-rank 分位数，与既有 harness 同一定义；
- 堆内存拿不到的部分用 postcard 编码字节近似，并在报告里**明确标注不是堆占用**；
- 注释、文档、输出说明一律中文。

## 4. 验收

1. `cargo run --release -p perf-baseline --bin clone-bench -- --beings 1000 --beings 10000 --json` 退出码 0，两个规模都有数字；
2. 12 字段归因表齐全，合计与整体的偏差已解释；
3. 至少两档事件日志长度，且能看出日志长度对 clone 成本的影响；
4. 三个候选方案各有：`state_hash` 一致性、是否需要 schema job、回滚语义、按实测数字的收益、风险等级；
5. 明确一个推荐 + 支撑数字，或明确「建议不做」；
6. 生产代码零改动（列出 `crates/` 下碰过的文件，应为空）；
7. `cargo test -p perf-baseline` 退出码 0。

## 5. 回滚方式

本 job 不进入出货代码：删除 `tests/performance/src/bin/clone-bench.rs` 与 `jobs/W3 归因批次-*` 即可，
不影响任何构建产物、快照格式、金样或人口基线。
