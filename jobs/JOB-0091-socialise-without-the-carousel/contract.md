# JOB-0091-socialise-without-the-carousel 契约

## 1. 身份与状态

- job_id：JOB-0091
- 状态：in-progress（2026-11-22；契约先落，验收在 verification 里逐条对）
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job / 外部决策：JOB-0009（`decide_intent` 七级优先级）、JOB-0023（查出「堆人主力是 Socialize → busiest_location」）、JOB-0066（给 Forage/Move 补座位）、JOB-0080（金样重生成的做法）
- 是否可与其他 job 并行：no；原因：改 `movement_system` 会改变所有金样世界的轨迹
- 并行时不会触碰的其他 owned paths：无（单文件实现 + 它的测试 + 人口门禁）

## 2. 目标

让 `Socialize` 不再把世界变成一台传送带。

实测（`realistic_earth` / seed 3，600 tick，36 人起步→570 存活）：移动 15,115 次，其中跨 region 10,323 次（68%），`A→B→A` 三连抖 7,277 次，单 tick 最多 191 人同时挪窝，最热两条流是 `tropical_rainforest 1 ⇄ oceanic 2`（2,662 / 2,647）。430 人动过，中位 4 次，p90 135 次，最多 408 次。

根因在 `crates/world-sim/src/systems/movement_system.rs` 的 `busiest_location_with_room`：它返回**全世界**人口最多且还有座位的那个点。于是所有 `goal == Belong` 的人同时看到同一个目标，集体搬过去；搬满后该点因 `count >= capacity_for(food_capacity)` 被排除，目标跳到下一个点，全队再搬过去；座位一腾出来，原地点又变成「最热闹」。目标自己在动，所以人永远在追。

1. `Socialize` 只在本 region 内挑目的地（社交是本地行为，不该看全世界；跨区移动留给 `Move` 与命运锚）。
2. `Socialize` 加迟滞：目的地人数必须**至少是当前地点人数的两倍**才值得走。
3. 行为改完后再补记录（逐条迁移事件或每日聚合），不把传送带记进事件流。

### 对应 capability

- `CAP-056`（Being 自主行动、需求、晋升活跃集）：本批把「每 tick 决策」的行为质量钉住，不新增字段。
- `CAP-044`（人口与承载）：人口分布会变，人口门禁必须重钉。

### 非目标

- 不改 `BeingIntent` 的取值与 `decide_intent` 的七级优先级；本批只改「意图同意之后往哪走」。
- 不改 `Forage` / `Move` / `Idle` / `Rest` 的规则。
- 不改状态字段、`Mutation` 集合、`SchemaVersion`、快照格式、事件种类。
- 本批不发移动事件（记录是后续 job；先把行为修对，否则记下来的是噪音）。
- 不做「按邻接边一格一格走」：v1 状态没有坐标邻接，仍是一步到位。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/systems/movement_system.rs
crates/world-sim/tests/cognition.rs（若现有断言依赖跨区社交，按新行为改）
tests/population/tests/movement.rs（新建：移动质量门禁）
tests/population/tests/baseline.rs
tests/population/tests/budget.rs
tests/population/tests/coverage.rs
tests/population/tests/stages.rs
tests/population/tests/money.rs
tests/population/tests/coverage.json、baseline.json（读数）
tools/dev/world-golden/**（仅重生成 `world-golden.txt`，不改工具）
docs/03-implementation-plan.md
docs/05-domain-runtime-contracts.md（movement_system 行）
docs/06-feature-matrix.md
docs/11-open-work.md
README.md
jobs/JOB-0091-socialise-without-the-carousel/**
```

### Forbidden paths

```text
packages/contracts/**（wire 形状不变）
apps/studio/**
crates/world-domain/**
crates/world-store/**
```

### 共享契约变更

- DTO/schema/RNG/tick 顺序/快照格式：**都不变**。变的是确定性行为（同样的状态 → 同样的新状态，只是目标选择规则变了），所以 `state_hash` 序列会变、金样要重生成。
- 这是可逆实现细节（AGENTS.md §2「可逆细节与不可逆决定」），不是边界改动。

## 4. 输入与约束

- 必读文档：`docs/05` §系统表 `movement_system` 行（:468）、`docs/06` CAP-056/CAP-044、`docs/11` 移动相关条目（:197-200）
- 当前快照版本：`SchemaVersion` 9（本批不动）
- 不可违反的不变量：
  1. 移动仍是**纯整数逻辑、零随机**：同状态同 tick 必得同结果。
  2. 一个 being 一 tick 最多一次 `SetBeingLocation`。
  3. 目的地必须仍有座位（`count < capacity_for(food_capacity)`），越界一个都不许。
  4. 囚犯不动（读 `law::prison_terms`）。
  5. 不得为了让测试变绿而放宽既有断言。
- 未决事项及采用的默认：迟滞倍数取 2——`Socialize` 的意图前提是「本地已有 ≥2 人」，两倍是最小的「明显更热闹」；常数写在 `movement_system.rs` 顶部常量并带读数注释。
- 安全能力：无权限面变更。
- 禁止引入的依赖/技术：不引入新 crate。

## 5. 设计摘要

- 模块与依赖边：只动 `movement_system` 内部；`busiest_location_with_room` 增加 region 过滤（只服务 `Socialize`）。
- 状态写者：仍只有 applier；`movement_system` 只推 `Mutation::SetBeingLocation`。
- 新命令/事件/proposal：无。
- 失败与降级：无新失败面（目标为 `None` 就原地不动）。
- 性能规模与最坏输入：原本「每 tick 至多算一次全场最热闹」变为「每 region 算一次」（参考世界 9 个 region），仍远小于 O(beings × locations)。
- 回滚方案：`git revert` 单条提交；金样随提交一起回滚。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `busiest_location_with_room(state, residents)` 全world 搜索 | 社交者跨 region 追人群，形成传送带 | 只在本 region 内挑 | `a_socialising_being_stays_in_its_own_region` |
| 目标取「人数最多」不看差距 | 两个地点人数接近时来回横跳 | 目标人数 ≥ 当前人数 × 2 才走 | `a_socialising_being_does_not_chase_a_slightly_larger_crowd` |
| 目标人数正好两倍 | 该走还是不走没有定义 | 边界包含：`>=` 走 | `a_socialising_being_joins_a_crowd_twice_its_size` |
| `Socialize` 座位检查 | 满员地点仍可能被选中 | 保留座位检查（既有测试） | `a_socialising_being_does_not_overfill_a_valley` |
| 世界轨迹 | 15,115 次移动 / 7,277 次抖动 | 两条读数必须显著下降 | `tests/population/tests/movement.rs` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`cargo test -p world-sim --all-targets`（3 条新规则单测 + 既有 movement 测试）。
- 边界/失败：座位满、目标是自己、两倍边界。
- 确定性/golden：`kernel-vectors` 应零变化（域层未动）；`world-golden` 234 向量重生成，连续两次校验幂等。
- 回放/存档：`just test-replay` 必须仍绿（`session_persistence` 与 `worldctl golden` 里钉死的哈希要重新钉）。
- 权限/安全：无。
- UI/E2E：不改界面；`apps/studio` 零变化。`just test-e2e` 仍绿。
- 性能：`just test-population` 墙钟不得显著变长（当前 60.8 s 量级）。

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just test
just verify
just test-population
just test-replay
```

### 完成定义

- 七条验收命令真实退出码记入 verification。
- 移动质量门禁有**修前/修后**两套实测数字（修前 15,115 / 10,323 / 7,277 已在本契约里）。
- 人口门禁各臂的期望数字重钉并写明理由。
- `bindings.ts` 无 diff；`SchemaVersion` 仍 9；事件种类不变。

## 7. 风险与恢复

- 主要风险：迟滞太强会让「社交」名存实亡（没人再挪窝），太弱则抖动残留。检测方式是门禁上界 + `world` 臂存活人数不塌。
- 次要风险：跨区社交被禁后，某些 region 里的人不再流向食物，饿死率上升。用 `test-population` 的存活/死亡读数判断；若显著恶化，记录偏差而不是偷偷放宽门禁。
- 回滚步骤：`git revert <commit>`，金样随之回滚。
- 备份/数据恢复：`.tmp/demo-data` 与 `.tmp/target-*` 都是开发产物，可删可重建。
- 需要人工确认的门：无（用户已明确「做吧」，m04468）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`busiest_location_with_room` 的 region 过滤是「本地社交」的入口；后续「移动记录」job 可在 `movement_system` 落点处接聚合计数器或事件。
- 下一 job 入口：移动可见化（跨区迁移的聚合事件 + 地图流向）。
- 若阻塞：不适用。
