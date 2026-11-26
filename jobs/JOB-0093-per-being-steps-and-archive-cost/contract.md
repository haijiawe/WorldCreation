# JOB-0093-per-being-steps-and-archive-cost 契约

## 1. 身份与状态

- job_id：JOB-0093
- 状态：in-progress（2026-11-22；契约先落，验收在 verification 里逐条对）
- owner：mobai
- 开始日期：2026-11-22
- 依赖 job / 外部决策：JOB-0092（迁徙回流、移动聚合事件、地图叠线）；本 job 是 JOB-0092 验收记录里自己列出的三条欠账
- 是否可与其他 job 并行：no；原因：改 `society.beings_moved` 的负载布局会改变所有走动过的臂的 state_hash 与归档体积
- 并行时不会触碰的其他 owned paths：无

## 2. 目标

JOB-0092 收口时把三件事记成「欠账」：迁徙回流只在一个世界取证、移动记录的代价没量、逐人轨迹不可重建。三件事都不改世界规则，只改「记录与取证」，所以打包成一个 job。

**欠账一：迁徙回流只有一个世界。** JOB-0092 的回流门禁只用 `realistic_earth` seed 3 一个世界（279 → 79 次迁徙、247 → 12 次回流、存活 618 → 577）。

**欠账二：逐人记录的真实体积没人量过。** `society.beings_moved` 每 tick 一条，payload 里带地点对与人数；归档文件到底涨多少、一条记录多少字节，全靠猜。

**欠账三：历史不能按人重放。** 聚合负载只记「A 地点 → B 地点 3 人」，不记是谁。于是「某个人这一生走过哪些地方」无法从记录里重建，只能从快照差分里推。

### 三条子目标

1. 迁徙门禁扩到八个世界（不同 archetype、不同 seed），钉回流比例上限，并允许 ice_world 这类 0 迁徙世界存在。
2. 用真实归档文件量出「一条记录多少字节、步行记录占多少、一个 tick 多少字节」，写成可复算的读数。
3. `society.beings_moved` 的负载改为逐步记名（每步：从哪、到哪、谁走的），让历史可按人重放；超长 tick 拆成连续多条事件而不是截断。

### 对应 capability

- CAP-035（自然层迁徙）：本批只加取证，不改迁徙规则。
- CAP-056（Being 自主行动）：本批把移动记录从「聚合流」升级为「逐步记名」。
- CAP-044（人口与承载）：人口门禁必须保证不被负载布局改动打破。

### 非目标

- 不改迁徙判据（`MIGRATION_MIN_GAIN`、`MIGRATION_RETURN_COOLDOWN_DAYS`）、不改 movement_system 的目的地规则。
- 不改 `GeographyView` 的形状、不改地图前端（叠线已经画的是区对流量）。
- 不做「按人查询历史」的投影视图（本 job 只保证记录本身可重建）。
- 不做归档压缩（那是独立取舍，已记在 docs/09）。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/systems/movement_system.rs（负载布局 + 拆分 + 单测）
crates/app-api/src/state_view/geography.rs（读逐步负载折成区对）
crates/app-api/tests/state_view.rs（流动投影测试改用新负载）
tests/population/tests/migration.rs（多世界门禁）
tests/population/baseline.json（三个走动臂的 state_hash 重钉）
docs/03-implementation-plan.md
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md（归档体积与未压缩的取舍）
docs/11-open-work.md
README.md
jobs/JOB-0093-per-being-steps-and-archive-cost/**
```

### Forbidden paths

```text
crates/world-domain/**（事件信封一个字段都没动）
crates/world-store/**（归档记录格式不变，变的是 payload 内容）
packages/contracts/**、apps/studio/**（投影形状未变，前端零改动）
crates/world-sim/src/nature/**（迁徙规则本批不动）
```

### 共享契约变更

- 事件 kind `society.beings_moved` 不变，payload 布局从「total u32、kept u32、每条 16+16+4」改为「steps u32、每步 16+16+16」。这是**持久化数据**的改变：旧存档里该 kind 的负载会被 `read_movement_payload` 判为不认识而跳过，投影少掉那段流动，但不报错、不崩。
- `GeographyView` 形状不动，`bindings.ts` 零 diff。

## 4. 输入与约束

- 必读文档：docs/05 系统表 movement_system 行、docs/06 CAP-035/CAP-056、docs/07 §3.2（流动叠线）、docs/11 移动条目。
- 当前快照版本：SchemaVersion 9（本批不动）。
- 不可违反的不变量：
  1. 一个 tick 里记下的步数必须等于这一 tick 的 `SetBeingLocation` 条数（拆分不丢步）。
  2. movement_system 仍是纯整数、零随机；同状态同 tick 同结果。
  3. 一处 being 一 tick 最多一次 `SetBeingLocation`。
  4. `read_movement_payload` 必须拒掉旧布局与截断负载，而不是误读。
  5. 不得为了让门禁变绿而放宽既有断言。
- 未决事项及采用的默认：
  - 每条事件最多 64 步（3,076 字节）；超出的 tick 拆成连续多条。取 64 是因为 census 世界一个 tick 通常只有几十步，64 覆盖绝大多数 tick，同时单条事件不至于到快照级别。
  - 负载里逐步带 `from`：`to` 已能推出「从哪走」需要查状态，但历史重放时状态可能已经变了，所以两个端点都写在记录里。
  - 多世界门禁的回流比例上限取 45%：实测八个世界 0–29.4%，修前是 89%。
- 安全能力：无权限面变更。
- 禁止引入的依赖/技术：不引入新 crate。

## 5. 设计摘要

### 逐步记名

- `MovedStep { from, to, being }`；`movement_payload(&[MovedStep])` = `steps u32` + 每步 48 字节；`read_movement_payload` 按 `4 + n*48` 校验长度。
- `run()` 收集 `Vec<MovedStep>`，末尾按 `MAX_STEPS_PER_EVENT` 分块，每块一条 `AppendEvent`；空 tick 不发事件。
- 事件的 subject 仍是「最忙的出发地点」（并列按 EntityId 升序），保证同一 tick 同一状态产生同一 subject。

### 投影

- `recent_flows` 把每条事件的步折成 region 对（同区丢弃），与迁徙事件合并、排序、取前 12。

### 多世界取证

- `many_worlds_stop_shuttling_too`：八个世界 × 600 tick，逐世界 `hops.len() >= 10` 才判比例，断言回流比例 ≤ 45%、总迁徙 ≥ 150、被判世界 ≥ 4。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| 聚合负载只有地点对与人数 | 无法回答「这个人去过哪」 | 每步记 from/to/being | `a_tick_of_walking_is_recorded_with_the_being_that_walked` |
| 每 tick 一条事件 | 一个 tick 走 65 人就会超载 | 超过 64 步拆成多条 | `a_crowded_tick_is_split_across_several_events` |
| 旧负载 36 B/流 | 读新负载必须拒旧布局 | 长度必须恰好 4+n*48 | `a_movement_payload_survives_the_round_trip` |
| 迁徙门禁只有一个世界 | 回流比例可能只是那个世界 | 八世界、比例上限 45% | `many_worlds_stop_shuttling_too` |
| 归档体积靠猜 | 不知道逐人记录的代价 | 三个世界实测字节/记录 | `.tmp/archstat.cjs` 读数写进验收记录 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`cargo test -p world-sim --lib movement_system`（21 条）、`cargo test -p app-api --test state_view`（17 条）。
- 边界/失败：空 tick 不发事件；65 步拆成 64+1；旧布局与截断负载被拒。
- 确定性/golden：kernel-vectors 零变化；world-golden 只覆盖生成/物化，预期零 diff。
- 回放/存档：`just test-replay` 必须仍绿。
- 权限/安全：无。
- UI/E2E：apps/studio 单测与 `just test-e2e-rebuild` 必须绿（本 job 不该改前端）。
- 性能：`just test-population` 墙钟不得显著变长。

### 验收命令（从仓库根运行）

```text
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

### 完成定义

- 四条验收命令真实退出码记入 verification。
- 多世界回流表写进 verification（八个世界的 migrations/bounce/alive）。
- 归档体积读数写进 verification（三个世界的 records、字节/记录、步行占比、放大倍数、每 tick 字节）。
- 六臂基线：计数器逐位未变；三个走动臂的 state_hash 重钉并写明「JOB-0092 换聚合负载时就该重钉、门禁只看 provenance」。

## 7. 风险与恢复

- 主要风险：旧存档里 `society.beings_moved` 的负载不再可读（36 B/流），那段流动在投影里消失。世界状态与回放不受影响（事件只是被跳过）。当前没有真实用户存档。
- 次要风险：事件条数变多（一个 tick 可能两条），归档体积上升；实测整卷涨 0.2–2.3%。
- 回滚步骤：`git revert <commit>`；baseline.json 的哈希随提交一起回滚。
- 备份/数据恢复：`.tmp/demo-data`、`.tmp/vol`、`.tmp/target-*` 都是开发产物，可删可重建。
- 需要人工确认的门：用户已明确「没做的呢去做了吧」（m05764），即 JOB-0092 记录的三条欠账。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`MovedStep` 与 `read_movement_payload` 是逐人轨迹的入口；要做「某人一生走过的地方」只需按 `being` 过滤事件。
- 下一 job 入口：把归档做成可压缩（docs/09 的取舍）、或做按人的历史查询投影。
- 若阻塞：不适用。
