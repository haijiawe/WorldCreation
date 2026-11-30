# default-world-1000-tick-audit 契约

## 1. 身份与状态

- job_id：`default-world-1000-tick-audit`
- 状态：completed
- owner：主 Agent
- 开始日期：2026-11-28
- 依赖 job：R11c3（`a204580`）已收口；本批不改生产代码，只做公开入口验收。
- 是否可与其他 job 并行：no。本批读取 `target/` 构建产物并独占 `jobs/default-world-1000-tick-audit/**`。
- 并行时不会触碰的其他 owned paths：无（本批不拥有 `crates/`、`docs/`、`tests/`、`tools/` 的任何路径）。

## 2. 目标

用公开 CLI 把**默认类地世界**（`seed=1`、`realistic_earth`）从第 0 tick 推进到第 1,000 tick，记录人口、事件、存档、回放、耗时与年度可达性；产出一份可核对的报告，并回答“默认世界一年能不能跑”。

### 对应 capability

- `CAP-018`：`worldctl new` 从内容包生成可推进的世界。
- `CAP-020`：`worldctl tick` 与 `worldctl replay` 的固定 tick / 提交顺序 / 回放验收。
- `CAP-031`：默认世界的天气与自然事件计数（仅作为 1,000 tick 读数，不是年度校准）。

### 非目标

- 不修任何缺陷；发现的问题只记录到 `report.md` 与 `verification.md`，另开 job。
- 不把 `census` 的 1,000 人测量世界与 `worldctl new` 的默认世界混为同一个世界。
- 不判 D3：本批没有逐日真实数据回放，只验证入口、存档、回放与 1,000 tick 行为。
- 不改 `crates/`、`docs/`、`tests/`、`tools/`、`justfile`、`AGENTS.md`。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
jobs/default-world-1000-tick-audit/**
```

### Forbidden paths（即使相关也不改）

```text
crates/**
docs/**
tests/**
tools/**
apps/**
services/**
justfile
AGENTS.md
HANDOVER.md
README.md
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 若 yes：不适用。本批只读取 schema 25 的快照与事件。

## 4. 输入与约束

- 必读文档：`docs/13` §3/§7、`docs/14` 的入口验收部分、`docs/05` 的系统注册表说明、`docs/10` 的 UI 推进预算。
- 相关 ADR：无新增；tick 语义、快照格式沿用现有 ADR。
- 当前数据/快照版本：`SchemaVersion=25`、`GeneratorVersion=4`、`Archetype::default()=realistic_earth`。
- 不可违反的不变量：
  - 同一构建、同一初始快照、同一输入日志必须得到同一 `state_hash`。
  - `worldctl replay` 不得写世界目录；分歧或越界必须 exit 1/2。
  - `worldctl tick --ticks` 是 tick 数，不是天数；默认日长 24 tick、默认年 360 天。
  - `census --ticks` 也是 tick 数；因为多数系统 cadence 是 24 tick，`census --ticks 360` 只有 15 个日边界，不能当一年。
- 未决事项及采用的默认：默认年长按 `DEFAULT_DAYS_PER_YEAR=360`；1,000 tick = 41 天 16 小时。
- 安全能力：只读写本地临时世界目录；不联网、不调用模型。
- 禁止引入的依赖/技术：不新增依赖，不改 Cargo 清单。

## 5. 设计摘要

- 模块与依赖边：`worldctl new` → `world-gen` 内容包 → `world-sim` 默认注册表；`worldctl tick` → `WorldSession`；`worldctl save/replay/query` → `world-store` 快照与投影。
- 状态写者：`world-sim`；本批不写世界状态，只驱动已有写者。
- 新命令/事件/proposal：无。
- 失败与降级：若一年（8,640 tick）在本机 15 分钟内跑不完，记录实际到达的 tick、性能数据与中断原因；不得把未到达的 tick 写成“已跑完”。
- 性能规模与最坏输入：500 人级默认世界、30 个系统、1,000 tick；记录墙钟与每 tick 平均耗时。
- 回滚方案：删除 `jobs/default-world-1000-tick-audit/` 与临时世界目录；不影响仓库状态。

### 行为提取表（领域 job 必填）

本批是入口验收，不改行为；下表只记录被验收的既有行为。

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `worldctl new` | 生成 `realistic_earth` 世界并写 `world.meta`/首份快照 | 不变 | `info-365/730/1000` 的 `world_id` 与 `output_blake3` 一致 |
| `worldctl tick` | 每次推进后持久化新存档代 | 不变 | `tick --ticks 1000` 后 `info` tick=1000 |
| `worldctl replay` | 从记录历史重放，不写世界目录 | 不变 | `replay --to 365` exit 0、无分歧；`--to 1001` exit 2 |
| `census` | 独立 1,000 人测量世界；360 tick 只有 15 个日边界 | 不变 | `census-360.json` 的 `calendar.day_boundary=15` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`worldctl new`、`tick 365`、`tick 730`、`tick 1000`、`info`、`save`、`replay`、`query` 各一次 exit 0。
- 边界/失败：`replay --to 1001` 必须 exit 2，不写世界。
- 确定性/golden：`replay --to 365` 的 `state_hash` 与 `info-365` 的 `state_hash` 一致；`first_divergence=null`。
- 回放/存档：年末 `save` 生成第 2 代快照；`info` 的 `latest_save.payload_hash` 等于 `state_hash`。
- 权限/安全：所有写入都在 `%LOCALAPPDATA%\wc-test-temp\`，不碰仓库数据目录。
- UI/E2E：不适用；本批只走 CLI。
- 性能（如有）：365 tick 3.64s、1,000 tick 29.65s；对照 UI `advance_world` 的 20s 截止。

### 验收命令（从仓库根运行）

```text
cargo run -q -p worldctl --bin worldctl -- new --world-dir <temp> --seed 1 --archetype realistic_earth
cargo run -q -p worldctl --bin worldctl -- tick --world-dir <temp> --ticks 1000
cargo run -q -p worldctl --bin worldctl -- info --world-dir <temp>
cargo run -q -p worldctl --bin worldctl -- replay --world-dir <temp> --to 365
cargo run -q -p worldctl --bin worldctl -- query --world-dir <temp> --view world_overview
cargo run -q -p worldctl --bin census -- --ticks 360
git diff --check
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- 默认世界到达 1,000 tick；`replay --to 365` 无分歧；`info` 与 `save` 的哈希一致。
- 报告区分 `worldctl` 默认世界与 `census` 测量世界，并明确 `census --ticks 360` 不是一年。
- 报告回答“一年能不能跑完”，给出 1,000 tick 与一年尝试的耗时与阻断原因。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：默认世界 30 个系统、8,640 tick 在本机可能超过 15 分钟；`worldctl tick` 只在调用结束写最终存档，中途中断不会留下部分年份。
- 失败检测：`info` 的 tick 小于 8,640；`tick` 退出码非 0；`replay` 分歧。
- 回滚步骤：删除 `jobs/default-world-1000-tick-audit/`；删除临时世界目录；不触碰仓库。
- 备份/数据恢复：临时世界目录可重建；`seed=1` 与 `realistic_earth` 是固定输入。
- 需要人工确认的门：一年跑不完时的后续方向（人口增长校准 / 性能）需要用户裁决，本批不自行改常数。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`jobs/default-world-1000-tick-audit/report.md`、`measured/` 下的 JSON 与命令日志；下一批若要改人口或气候，可直接引用 365/730/1,000 tick 的哈希与计数。
