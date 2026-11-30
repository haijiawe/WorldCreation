# R28 城市/地区层级 契约

## 1. 身份与状态

- job_id：`r28-city-hierarchy`
- 状态：passed
- owner：MainAgent（用户委托）
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R26（`Household` 实体活性）、R27（家庭 v1，schema 29）、`docs/09` OPEN-46
- 是否可与其他 job 并行：no；原因：本批改 `WorldState` schema、快照支持版本与投影生成物，必须独占
- 并行时不会触碰的其他 owned paths：无（串行批次）

## 2. 目标

把地理层从 `Region → Location` 两级补成 `Region → City → Location` 三级：城市是状态里的真实实体，每个区域至少一座城，地点仍只挂区域；投影与 Studio 能显示城市、城市覆盖的地点计数、活人与可选现实参照。可观察结果：默认 28 人与 1000 人世界都有 **7 个城市、14 个地点**，`worldctl info` 报 `city_count=7`，回放无分叉。

### 对应 capability

- `CAP-030`：地质、地形、地理、领土（地理层级部分）
- 设计格 `S6-E1` / `S7-E1`：城市/聚落层级与地点归属

### 非目标

- 本批不做什么：城市边界、城市政府/议会、独立财政、城市人口普查、城市间距离/路网、真实行政区划、世界内经纬度、迁移/建城/拆城命令。
- 城市不是 `Location` 的别名，也不是把地点按名字临时分组；`City` 只有 `region` 一个上级，地点仍只挂 `region`。
- 现实参照城市只是气候带类比标签，不参与裁决、不是世界坐标。
- 不属于本批但发现的问题记录位置：`docs/09` OPEN-46（城市边界/政府/真实经纬度仍缺）；`docs/16` R29+ 队列。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/geo.rs
crates/world-sim/src/state.rs
crates/world-sim/src/lib.rs
crates/world-sim/src/event.rs（仅补 Physical 字面量的 cities 空表）
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/world-store/README.md
crates/app-api/src/materialise.rs
crates/app-api/src/state_view/geography.rs
crates/app-api/src/state_view/mod.rs
crates/app-api/tests/state_view.rs
tools/dev/contracts-gen/src/main.rs
tools/dev/worldctl/src/commands.rs
tools/dev/worldctl/tests/cli.rs
apps/studio/src/state/geography/GeographyPanel.tsx
apps/studio/src/state/geography/GeographyPanel.test.tsx
apps/studio/src/state/client.ts
apps/studio/src/state/client.test.ts
apps/studio/src/state/StateViewPanel.test.tsx
apps/studio/src/map/MapSection.test.tsx
apps/studio/src/map/WorldMap.test.tsx
apps/studio/src/map/RegionMap.test.tsx
apps/studio/src/map/LocationInterior.test.tsx
apps/studio/src/map/mapDrill.test.ts
apps/studio/src/pages/world/eventPlace.test.ts
packages/contracts/src/generated/**
tests/kernel-vectors/golden/kernel-vectors.txt
jobs/r28-city-hierarchy/**
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/15-144-grid-audit.csv（S6-E1/S7-E1）
docs/16-remaining-work-queue.md
docs/agent-map.md
README.md
HANDOVER.md
AGENTS.md
crates/world-sim/CALIBRATION.md
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/systems/**（本批不加系统、不改 tick 顺序）
crates/world-ai/**、crates/agent-runtime/**
apps/studio/src/**（除上面列出的地理/状态测试与投影消费文件）
services/**、sidecars/**
tests/population/baseline.json（系统计数未变；六臂哈希重钉在验证阶段单独记录）
docs/03-implementation-plan.md
jobs/r27-family-v1/**（只读对照）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：yes。
- `SchemaVersion` 29→30；`Physical` 末尾追加 `cities`。无迁移器，29 及更旧快照按既有政策拒绝。
- 投影 `GeographyView` 追加 `cities`，`LocationRow` 追加 `city`/`city_name`；`worldctl info` 追加只读 `city_count`。
- 不新增系统、不改 tick 顺序、不改 RNG；城市只在 `materialise` 一次建成，运行期不变。

## 4. 输入与约束

- 必读文档：`docs/13` §R28、`docs/14` D1/D2/D3、`docs/05`、`docs/06` CAP-030、`docs/07` 地理面板、`docs/09` OPEN-46、`docs/10` 快照、`docs/16` R28 出口判据、`AGENTS.md`。
- 相关 ADR：ADR-0004（核心重写）；无新增 ADR（城市不改变不可逆边界之外的东西；schema 变更按既有版本策略）。
- 当前数据/快照版本：R27 为 schema 29，支持 29；本批改 30，只支持 30。
- 不可违反的不变量：
  - 同一构建、同初始快照、同命令日志必须同 `state_hash`。
  - 城市 id 用 `EntityKind::Settlement`，同一区域的城市与 region 计数器一一对应，稳定排序。
  - 一个地点只能属于一个城市；城市不能覆盖另一区域的地点。
  - 城市是只读状态实体，不产生 proposal/command，不影响系统裁决。
  - 现实参照不参与任何计算，经纬度是整数微度，域层不得用浮点。
- 未决事项及采用的默认：OPEN-46 采用“城市=区域内地点集合，可选气候参照城市，不是真实行政区/经纬度”；城市政府/边界/财政仍 OPEN。
- 安全能力：无新增外部输入；快照读取继续拒绝旧 schema。
- 禁止引入的依赖/技术：不引入地理信息库、浮点坐标、GIS/行政区数据、UI 反向依赖 Rust。

## 5. 设计摘要

- 模块与依赖边：`world-sim::geo` 只含静态参照表；`state::City` 属领域状态；`app-api::materialise` 建城；`app-api::state_view::geography` 只读投影；Studio 只消费生成契约。
- 状态写者：`world-sim`/`app-api::materialise` 初始化时写一次；运行期无写者。
- 新命令/事件/proposal：无。
- 失败与降级：未知气候码返回 `None`（不猜参照）；投影缺 region 时 `region_name` 空串；没有城市的旧状态地点 `city=null`，UI 显示“未归属城市”。
- 性能规模与最坏输入：城市数等于 region 数（默认 7）；每个城市覆盖 2 个地点；投影 O(城市 + 地点 + 活人)。
- 回滚方案：回退本批提交并恢复 schema 29；旧快照不迁移。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `Physical.regions`/`locations` 与 `materialise` 原循环 | 每区域 2 地点，地点只挂 region | 每区域建 1 城，城覆盖该区 2 地点；地点仍只挂 region | `materialised_state_has_regions_locations_and_a_clock` |
| `EntityId` 种类表 | Region/Location 已有独立种类 | 复用 `Settlement` 作为城市 id，counter=region_counter | 同上 + `cities_are_real_entities_and_locations_echo_their_city` |
| `docs/15` S6-E1/S7-E1 | 只有区域/地点，无城市 | 三级层级；投影与 UI 可读 | `GeographyPanel` 城市表用例、`state_view` 城市用例 |
| `docs/09` OPEN-46 | 无 City/真实经纬度 | 城市实体 + 15 个气候参照城市，明确不是世界坐标 | `geo.rs` 15 码覆盖测试 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`geo.rs` 15 个气候码都有参照、气候 7 是宿州；`materialise` 每区域 1 城、2 地点、参照按气候码；投影城市行/地点城市回显；`worldctl info city_count`。
- 边界/失败：未知气候码返回 `None`；没有参照的城市显示“无现实参照”；没有城市的地点显示“未归属城市”；schema 29 快照被公开读取器拒绝。
- 确定性/golden：`kernel-vectors` schema 30 重生成并 `--check`；`world-golden` 234 vectors 不变；两档真实世界 replay `first_divergence=null`。
- 回放/存档：28 人一年、1000 人 1000 tick 的 `worldctl replay`；`world-store` round-trip 与 schema 版本测试。
- 权限/安全：无新增入口；旧 schema 拒绝。
- UI/E2E：Studio `GeographyPanel` 城市指标/城市表/参照/地点城市列；其余地理夹具补 `cities`/`city`。
- 性能（如有）：本批不加系统；只对照 R27 的事件/变更计数证明行为未变（28 人 54,845 事件 / 1,856,570 mutations；1000 人 7,829 / 4,403,465）。

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just check-assets
cargo fmt --all --check
cargo clippy --all-targets --all-features --jobs 2 -- -D warnings
cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cargo run --quiet -p repo-map -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
just test-population
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- `CAP-030` 与 `S6-E1`/`S7-E1` 有真实入口和证据，D 级不越级。
- 无越界依赖，生成物无 diff。
- schema 30 golden/replay/round-trip 通过；旧 schema 拒绝有测试。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job（城市边界/政府/财政/迁移仍 OPEN-46）。

## 7. 风险与恢复

- 主要风险：schema 30 使 R27 真实快照全部失效；城市被误解为“真实行政区”；参照城市被当成世界坐标。
- 失败检测：`world-store` 旧版本测试、`kernel-vectors`/`world-golden` 校验、两档真实 `new` 初始哈希、replay 分叉、Studio 城市表用例。
- 回滚步骤：`git revert` 本批提交，恢复 `SchemaVersion=29` 与生成物；旧快照不做迁移。
- 备份/数据恢复：证据目录 `jobs/r28-city-hierarchy/world-28`、`world-1000` 保留为原始快照；不覆盖 R27 证据。
- 需要人工确认的门：无（OPEN-46 默认由本批记录，仍保留为 OPEN）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`Physical.cities`/`City`、`CityRow`、`GeographyView.cities`、`worldctl info city_count`、`jobs/r28-city-hierarchy/world-*`。
- 下一 job 入口：R29 疾病/医疗/婴儿孕产妇死亡（`docs/16`）；城市边界/政府/财政仍属 OPEN-46，不自动进入 R29。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate：无。
