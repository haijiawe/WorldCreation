# JOB-0092-migration-bounce-and-visible-movement 契约

## 1. 身份与状态

- job_id：JOB-0092
- 状态：in-progress（2026-11-22；契约先落，验收在 verification 里逐条对）
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job / 外部决策：JOB-0023（Socialize 传送带）、JOB-0066（座位检查）、JOB-0091（社交不再追人群；本 job 接着修剩下的另一半抖动）
- 是否可与其他 job 并行：no；原因：改 nature_life_system 与 movement_system 会改变所有跑 tick 的读数
- 并行时不会触碰的其他 owned paths：无

## 2. 目标

JOB-0091 之后，世界上还剩两处「人明明在动，但看不出为什么、也看不见」的问题，外加一处一直没定论的读数不稳。三件事打包成一个 job，因为它们共用同一套验收（人口门禁 + 金样 + 地图）。

**问题一：迁徙在回流。** realistic_earth / seed 3、600 tick：迁徙 279 次，其中 247 次（89%）的人在 60 tick 内又搬回原 region；流向几乎完全对称（同一对 region 23 / 23）。根因是 best_neighbour_with_room 只比较「人均食物」，而 A 送走一批人之后 A 的人均食物上升、B 下降，下一轮反过来又成立。

**问题二：六臂基线的读数到底稳不稳。** JOB-0091 重钉 tests/population/baseline.json 时，nature_live 出现过两套值（829/2/173 与 790/18/228），当时无法解释，只能以门禁环境为准并记成剩余风险。

**问题三：逐人移动没有记录。** movement_system 每 tick 推 SetBeingLocation，但全仓只有迁徙会发事件（nature.population.migration）。于是地图上看不到人在流动，回放里也看不到「这一步谁去了哪」。

### 三条子目标

1. 迁徙不再搬回去：加「值得走」判据 + 回流冷却。
2. 把基线读数的稳定性查清，能复现就写成不变量，不能复现就写清依赖。
3. 每个 tick 的走法压成一条聚合事件，投影把最近 30 tick 的流动折成区对，地图画带箭头的虚线。

### 对应 capability

- CAP-035（自然层迁徙）：本批改「往哪迁、能不能马上迁回去」。
- CAP-056（Being 自主行动）：本批给移动加记录，不新增字段。
- CAP-044（人口与承载）：人口门禁必须保证不被这三处改动打破。

### 非目标

- 不改 BeingIntent、decide_intent 的优先级，不改 Forage/Move/Socialize 的目的地规则（JOB-0091 已定）。
- 不改 Mutation 集合、SchemaVersion、快照格式；只新增一个事件 kind。
- 不做「按邻接边一格一格走」。
- 不给逐人移动单独发事件（一 tick 几百人会让事件流淹掉；只发聚合）。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/nature/race.rs
crates/world-sim/src/systems/nature_life_system.rs
crates/world-sim/src/systems/movement_system.rs
crates/world-sim/tests/registry_validation.rs（冲突表重生成）
crates/app-api/src/state_view/geography.rs
crates/app-api/src/state_view/mod.rs
crates/app-api/tests/state_view.rs
tools/dev/contracts-gen/src/main.rs（把新行类型登记进导出表）
packages/contracts/src/generated/bindings.ts、index.ts（重生成）
apps/studio/src/map/WorldMap.tsx
apps/studio/src/map/MapSection.tsx
apps/studio/src/map/map.css
apps/studio/src/map/WorldMap.test.tsx
apps/studio/src/map/MapSection.test.tsx
tests/population/tests/migration.rs（新建：迁徙回流门禁）
tests/population/baseline.json（若读数变化才动）
docs/03-implementation-plan.md
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/07-studio-ui-and-projection.md
docs/11-open-work.md
README.md
jobs/JOB-0092-migration-bounce-and-visible-movement/**
```

### Forbidden paths

```text
crates/world-domain/**（事件信封复用既有字段）
crates/world-store/**
apps/studio/src/pages/**（地图叠层不改事件分区）
```

### 共享契约变更

- 新增事件 kind society.beings_moved（payload：total u32 LE、kept u32 LE、每条 16+16+4 字节的 from/to/count）。
- GeographyView 新增 flows: RegionFlowRow[]（from_region/to_region/count），bindings.ts 随 contracts-gen 重生成。
- 这是**新增**而不是改形状：既有字段一个没动，读旧快照的客户端仍能解析。

## 4. 输入与约束

- 必读文档：docs/05 系统表 movement_system 行、docs/06 CAP-035/CAP-056、docs/07 §4.1（投影语义）、docs/11 移动相关条目。
- 当前快照版本：SchemaVersion 9（本批不动）。
- 不可违反的不变量：
  1. 迁徙仍只发生在相邻 region 之间，且目的地必须有座位。
  2. 一次迁徙的人数仍由 migration_size 决定，不因新判据缩水。
  3. movement_system 仍是纯整数、零随机；同状态同 tick 同结果。
  4. 一个 being 一 tick 最多一次 SetBeingLocation。
  5. 聚合事件里的 total 必须等于这一 tick 真的发生的移动次数（含被截断掉的流）。
  6. 不得为了让门禁变绿而放宽既有断言。
- 未决事项及采用的默认：
  - 「值得走」的倍数取 2（人均食物至少两倍）；取 1 等于没判据，取 3 会让迁徙几乎停摆。
  - 回流冷却取 4 天；十二 tick 一看的节奏下，四天正好打断「下次检查立刻回去」。
  - 流动窗口取 30 tick、最多 12 条：再长会把「刚才」变成「最近一阵」，再多会糊成一团。
- 安全能力：无权限面变更。
- 禁止引入的依赖/技术：不引入新 crate。

## 5. 设计摘要

### 迁徙

- race.rs 新增 worth_migrating(source_stock, source_beings, dest_stock, dest_beings)：用 i128 交叉相乘比较人均食物，避免整数除法丢精度；空 region 只要有食物就算值得去。
- race.rs 新增 moved_into_recently(records, from, to, day)：看最近 512 条迁徙记录里有没有反向的、且落在冷却窗口内。
- nature_life_system.rs 每 pass 扫一次迁徙记录，候选循环里先判「值得走」再判「不是刚回来」。试过「压力极高时绕过冷却」的逃生阀：实测把回流放回 68%+，已删除，不留死常量。

### 移动记录

- movement_system 的写集加 StateLens::Narrative，每个 tick 把 (from, to) → 人数 压成一条 society.beings_moved；超过 8 条流时按人数降序截断，total 仍记全部。
- geography.rs 的 recent_flows 扫最近 30 tick 的活日志，把走法与迁徙都折成 region 对（同区移动丢掉），排序后取前 12。

### 地图

- WorldMap 新增 flowPairs：带箭头的虚线，与路线错开 7 个单位以免重合；人数 > 1 时画角标；图例说明「最近 30 tick 真的走动过的人」。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| best_neighbour_with_room 只比人均食物 | 迁徙 279 次、回流 247 次 | 目的地人均食物 ≥ 2 倍才走 | a_move_has_to_buy_something |
| 没有回流冷却 | 同一对 region 反复对搬 | 4 天内不许原路返回 | a_region_cannot_send_people_back_the_way_they_came |
| 迁徙门禁 | 回流 89% | 600 tick 内 < 60 | tests/population/tests/migration.rs |
| movement_system 只推 SetBeingLocation | 地图与回放里看不到人走 | 每 tick 一条聚合事件 | a_tick_of_walking_is_recorded_as_one_aggregate_event |
| GeographyView 没有流量字段 | 前端拿不到「刚才谁往哪走」 | 30 tick 窗口折成区对 | recent_moves_are_folded_into_region_flows |
| 地图只有路线 | 只有「有路可走」，没有「真的有人走」 | 带箭头虚线叠层 | WorldMap / 流动叠线 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：cargo test -p world-sim（race 两条 + movement 三条 + registry 冲突表）、cargo test -p app-api --test state_view（三条流动测试）。
- 边界/失败：零人数、窗口边界、端点不在本页、未知地点。
- 确定性/golden：kernel-vectors 应零变化；world-golden 只覆盖生成/物化，预期零 diff（若变则重生成）。
- 回放/存档：just test-replay 必须仍绿。
- 权限/安全：无。
- UI/E2E：apps/studio 单测 + just test-e2e-rebuild 必须绿。
- 性能：just test-population 墙钟不得显著变长。

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

### 完成定义

- 七条验收命令真实退出码记入 verification。
- 迁徙门禁有修前/修后两套实测数字（修前 279 / 247 已在契约里）。
- 六臂基线要么逐位未变（写明为什么），要么重钉并写明理由。
- bindings.ts 的 diff 只有新增 RegionFlowRow 与 GeographyView.flows；SchemaVersion 仍 9。

## 7. 风险与恢复

- 主要风险：回流冷却会让「隔壁真的很富」也去不了，迁徙总量下降 279 → 79 是本 job 承认的代价（存活 618 → 577）。门禁只钉回流上限，不钉迁徙下限，但保留「迁徙非空」断言防止世界冻住。
- 次要风险：聚合事件让事件日志每 tick 多一条，长期归档体积变大。已按 tick 聚合（不是按人），最坏 1 条/tick。
- 回滚步骤：git revert <commit>；金样与 baseline.json 随提交一起回滚。
- 备份/数据恢复：.tmp/demo-data 与 .tmp/target-* 都是开发产物，可删可重建。
- 需要人工确认的门：用户已明确「三项打包成一个 job 全做」（m05049）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：society.beings_moved 是「移动可见化」的入口，后续要画逐人轨迹或做迁徙统计都从这条事件出发；recent_flows 的窗口与上限是投影侧可调参数。
- 下一 job 入口：把流动做成时间轴（而不是只有一个窗口），或者在区级图上画区内地点的流动。
- 若阻塞：不适用。
