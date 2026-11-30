# default-world-1000-tick-audit 验收

> 日期：2026-11-28。工作树起点 `a204580`（R11c3 收口）。本批只新增 `jobs/default-world-1000-tick-audit/**`，不改生产代码。

## 1. 已实测

### 1.1 默认世界生成与 1,000 tick

输入：`--seed 1 --archetype realistic_earth`。临时世界在 `%LOCALAPPDATA%\wc-test-temp\perf-*`。

| 命令 | 退出码 | 关键读数 |
|---|---:|---|
| `cargo run -q -p worldctl --bin worldctl -- new --world-dir <perf-0> --seed 1 --archetype realistic_earth` | 0 | 28 being、18 物种、14 地点、`state_hash=0877c991…` |
| `cargo run -q -p worldctl --bin worldctl -- tick --world-dir <perf-365> --ticks 365` | 0 | 3.64 s；511 being / 510 存活；`ce00de78…` |
| `cargo run -q -p worldctl --bin worldctl -- tick --world-dir <perf-730> --ticks 730` | 0 | 13.16 s；991 being / 989 存活；`4284740b…` |
| `cargo run -q -p worldctl --bin worldctl -- tick --world-dir <perf-1000> --ticks 1000` | 0 | 29.65 s；1,299 being / 1,295 存活；`03568751…` |

证据：`measured/info-0.json`、`info-365.json`、`info-730.json`、`info-1000.json`、`perf-365.txt`、`perf-730.txt`、`perf-1000.txt`。

### 1.2 存档与回放

| 命令 | 退出码 | 结果 |
|---|---:|---|
| `worldctl replay --world-dir <perf-1000> --to 365` | 0 | `ticks_compared=365`、`first_divergence=null`、`state_hash=ce00de78…`，与 `info-365` 一致 |
| `worldctl replay --world-dir <perf-1000> --to 1001` | 2 | `cannot replay to tick 1001: the world was last saved at tick 1000`；不写世界 |
| `worldctl query --world-dir <perf-1000> --view world_overview` | 0 | revision 1000、1,295 存活、14 地点、7 区域 |

证据：`measured/replay-365.json`、`replay-365.exit.txt`、`replay-1001.stderr.txt`、`replay-1001.exit.txt`、`overview-1000.json`。

`info-1000` 的 `latest_save.payload_hash` 与 `state_hash` 同为 `03568751…`；`payload_len=894,566` 字节，schema 25。

### 1.3 1,000 tick 事件

`worldctl query --view event_feed --limit 500` 分 8 页取到 **3,567** 条事件，最早 tick 456、最晚 tick 999。逐页汇总后只保留 `measured/events-1000-summary.json`（行数、tick 范围与 kind 计数）；原始 3,567 行不随 job 提交，避免把 1 MB 的临时事件流塞进仓库。主要计数：

- `being.born` 674
- `being.contact` 1,000
- `water.shortage` 243
- `nature.weather.extreme` 26
- `nature.plague.start` 26
- `nature.environment.degrade` 4
- `nature.disaster.start` 3
- `being.died` 3

tick 0–455 的事件已被保留策略裁掉，不能从事件流恢复总出生数；总出生数来自 `info` 的人口恒等式（1,299 − 28 = 1,271）。

### 1.4 `census` 的 tick 语义

`cargo run -q -p worldctl --bin census -- --ticks 360`：exit 0；1,544 存活、544 出生、0 死亡、148 条 `water.shortage`；`calendar.day_boundary=15`。证据 `measured/census-360.json`。

**结论：`census --ticks 360` 是 15 天，不是一年。** 不能拿它当年度证据；`census` 还是 1,000 人测量世界，和 `worldctl new` 的 28 人默认世界不同。

### 1.5 一年尝试

从 tick 730 继续 `tick --ticks 7910` 到 8,640：

- 开始 2026-11-28 07:59:10 +08:00，停止 08:14:39 +08:00；
- 墙钟 15 分 29 秒，`worldctl` CPU 893.34 秒；
- 最新存档仍是 tick 730（generation 3，`4284740b…`），没有年度快照；
- 进程被主动停止，未产生年度结果。

证据：`measured/year-attempt.txt`。该结果只证明“当前默认世界规模下一年推进超时”，不是“一年不可能”。

### 1.6 仓库门禁

| 命令 | 退出码 |
|---|---:|
| `cargo test -p world-sim` | 0 |
| `cargo fmt --all --check` | 0 |
| `git diff --check` | 0 |

## 2. 推断

- 1,000 tick 29.65 秒超过 `advance_world` 的 20 秒截止，因此 Studio 在该上限内推不完 1,000 tick；这是从两个已记录数字直接比较得出，没有跑 UI，但 CLI 与 UI 走同一 `WorldSession` 推进路径。
- 一年尝试超过 15 分钟与人口增长带来的状态/事件膨胀方向一致；没有 profile，不能断言唯一根因。
- 28 人开局 + 14 地点 × 4 出生/日上限，解释了 42 天 1,271 次出生的量级；这是算术解释，不是对“设计意图”的判断。

## 3. 未验证

- 没有跑 Studio 的 `advance_world` 20 秒路径；`29.65s > 20s` 是 CLI 与预算的比较，不是 UI 实测。
- 没有做性能 profile；不知道每 tick 成本里系统计算、状态克隆、事件归档、快照序列化各占多少。
- 没有跑完整 8,640 tick；年度人口、年度水账、年度事件保留都未测。
- 没有跨 seed 重复；所有读数都是 `seed=1`。
- 没有验证窗口/保留策略的具体上限；只知道 tick 456 之前的事件已不可查。

## 4. 偏差

- 原计划是“默认世界第一年”，实际完成为“1,000 tick 体检 + 一年尝试受阻”。job 名称、契约和报告已按实际结果改写，不把 1,000 tick 写成一年。
- 1,000 tick 的 29.65 秒是单次冷启动后的测量；没有重复三次取中位数，不能当稳定性能基线。
- `census-360` 是 15 天；报告已显式标注，未拿它当年度读数。

## 5. 剩余风险

- 若下一批直接改人口常数，会同时移动六臂基线、`state_hash`、年度水账与粮食读数；必须先裁决目标，再动常数。
- 若先做性能优化，人口爆炸仍会让“一年”在语义上不成立；优化只能缩短到达爆炸的时间。
- `worldctl tick` 的 `--ticks` 与 `census --ticks` 都是 tick；文档若继续用“ticks=days”表述，会把 15 天写成一年。入口统一（`--days`）是独立的一批。
- 事件保留窗口使年度因果审计不完整；年度报告需要单独的归档/保留策略。

## 6. 结构化判定

- `CAP-018`：部分。`new → tick → save → replay` 公开链路通过；但默认世界规模与一年入口未成立。
- `CAP-020`：已交付。365 tick 回放逐位一致，越界回放 exit 2，存档哈希一致。
- `CAP-031`：部分。1,000 tick 内天气/自然事件有计数；没有年度气候读数，也没有逐日真实回放。
- 设计格 `S6/E3`：仍 D2；本批只补入口证据，不升级 D 级。
