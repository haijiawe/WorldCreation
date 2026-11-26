# JOB-0118 物质实体进事件流 — 契约

## 1. 身份

- 工单号：JOB-0118
- 标题：物质实体进事件流
- 回滚点：JOB-0117 的绑定提交（03985d55eb6bba5f7888e261b9c2b50a4738c865）
- 前置：JOB-0109（器物履历读口）已交付，但当时如实记录「物质层没有落盘时间线」。

## 2. 目标

A. `WorldState::has_entity` 认物质六张表（地块、建筑、田块、畜群、矿脉、载具），否则 `Mutation::AppendEvent` 会拒掉一切以它们为主体的事件。
B. `event::place_of` 补六个分臂：这六种实体自己记着 `location`，事件地点由内核在写入时按当时状态记下，绝不事后倒推。
C. 六个物质系统各自发事件：施工 39（落成、倒塌）、维护 45（修葺、倒塌）、耕作 47（收成）、畜牧 48（添口、出栏、死光）、开采 43（采空）、运输 49（上路、到站）。
D. 事件种类的中文名进 `crates/app-api/src/history.rs` 的 `event_kind_name`，让履历显示「田块收成」而不是 `material.field_harvested`。

**不做**：创建类动作不发事件（开地、开矿、开田、开群、造车）。理由是这些动作一物一次、量最大，既会灌满事件预算，又对「它经历过什么」帮助很小；如实写进 `notes` 而不是假装查得到。

## 3. 范围与所有权

**Owned**：

- `crates/world-sim/src/material.rs`（十个事件常量 + `material_event` 帮手）
- `crates/world-sim/src/state.rs`（`has_entity` 补六张表）
- `crates/world-sim/src/event.rs`（`place_of` 六臂 + 两条单测）
- 六个系统文件（`construction_system.rs`、`maintenance_system.rs`、`farming_system.rs`、`husbandry_system.rs`、`extraction_system.rs`、`logistics_system.rs`）
- `crates/world-sim/tests/registry_validation.rs`（冲突集重钉）
- `crates/app-api/src/history.rs`（十个中文名 + 模块文档与 `notes` 改写 + 两条单测）
- `tests/population/baseline.json`（六组 state_hash 重钉）

**Forbidden**：

- 不升 `SchemaVersion`（事件种类名不进状态布局，仍 19）
- 不动 `assets/content/`（内容包与 manifest 不变）
- 不改 `Vehicle` / `Herd` 等结构字段
- 不给创建类动作补事件

## 4. 输入与约束

1. 事件 payload 只带这件事必需的字节，全部小端：收成克数 i64（8 字节）、剩余头数 u32（4 字节）、抵达 tick u64（8 字节）、修葺后完好度 i32（4 字节）；其余为空。
2. 六个系统的 `META` 写面必须声明 `StateLens::Narrative`，否则冲突表与实际写入不符。
3. 事件主体必须是实体本身（地块、建筑……），不是人；地点由内核记。
4. 确定性：事件顺序依赖系统内遍历顺序（`BTreeMap` 升序），不允许用 `HashMap`。
5. 不做事件去重；同一 tick 同一实体可以有多条（例如既收成又采空不会，但同一天多块田会）。
6. 事件预算：六组对照的 `events_kept` 必须仍在 `< 5_000`。
7. `history.rs` 不得为了好看编造行；查不到就写 `coverage = partial` 并说明。

## 5. 行为提取

| 系统 | 触发条件 | 事件 | payload |
| --- | --- | --- | --- |
| 施工 39 | 进度从 < 100% 到 ≥ 100% | `material.structure_built` | 空 |
| 维护 45 | 磨损归零（该塌） | `material.structure_collapsed` | 空 |
| 维护 45 | 修复后完好度上升 | `material.structure_repaired` | 新完好度 i32 |
| 耕作 47 | 一季收成克数 > 0 | `material.field_harvested` | 克数 i64 |
| 畜牧 48 | 体况归零，群被移除 | `material.herd_lost` | 空 |
| 畜牧 48 | 抽签添口 | `material.herd_calved` | 新头数 u32 |
| 畜牧 48 | 超载重出栏 | `material.herd_slaughtered` | 剩余头数 u32 |
| 开采 43 | 已采量达到储量 | `material.deposit_exhausted` | 空 |
| 运输 49 | 车出发 | `material.vehicle_departed` | 抵达 tick u64 |
| 运输 49 | 车到站 | `material.vehicle_arrived` | 空 |

## 6. 验收命令

- `cargo test -p world-sim --all-targets`
- `cargo test -p app-api`
- `cargo test -p world-sim --test registry_validation`（10 passed，冲突集 887）
- `cargo test --manifest-path tests/population/Cargo.toml --test budget`
- `cargo test --manifest-path tests/population/Cargo.toml --test baseline`（8 passed）
- `cargo run -q -p kernel-vectors -- --check` 与 `cargo run -q -p world-golden -- --check`（都应零 diff）
- 四条仓库门禁：`just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`

## 7. 交付物

1. 十个事件常量与 `material_event`
2. `has_entity` 六表、`place_of` 六臂
3. 六个系统的事件发射与 `META` 改声明
4. 冲突集重钉到 887
5. `history.rs` 十个中文名与文档改写
6. 新增单测：event 2 条、construction 1 条、farming 1 处断言、husbandry 2 处、extraction 1 处、logistics 2 处、history 1 条
7. 六组 `baseline.json` 重钉与 reason 中文说明
8. 本条契约与本单 verification

## 8. 风险与回滚点

- 风险一：事件写多了会顶到 `events_kept` 预算。实测 `--test budget` 3 passed，仍在 `< 5000`。
- 风险二：`Narrative` 写面让冲突集从 767 涨到 887，任何新增同阶段事件写者都会继续涨；重钉流程已写进 `registry_validation.rs` 的文档注释。
- 风险三：物质履历仍可能是空的（创建不记），读口已如实说明，不会编造。
- 回滚点：JOB-0117 的绑定提交 03985d55eb6bba5f7888e261b9c2b50a4738c865。