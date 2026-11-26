# JOB-0101 契约：人会老，寿数到了就死

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0101 |
| 状态 | 已交付 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0097（同位表 `Society.roles` 的先例）、JOB-0098（食物量纲）、JOB-0100（同位表手法第二次用） |
| 可并行 | 否：改的是 `Society` 布局、注册表、金样与六组对照 |
| 回滚点 | 42fc5d4（JOB-0100 主体）+ 4f25307（JOB-0100 绑定） |

## 2. 目标

`Being` 只有六个字段，没有年龄，死亡完全由饥饿驱动——世界里的「人」不会老，也就没有继承、
没有退休、没有老少之分。本 job 让年龄存在，并让它有后果：

- **子目标 A（年龄从哪来）**：每个人有年龄与寿数，生成期的人不是零岁（否则前十六年没人能生育、没人能上工）。
- **子目标 B（会老）**：每「日」长一天。
- **子目标 C（会死）**：到达寿数就自然死亡，走与饿死同一条事实通道（`being.died`）。
- **子目标 D（育龄与童工）**：只有育龄成年人能生育，孩子不上工、不领工资。
- **子目标 E（重钉）**：`SchemaVersion`、四类金样、六个对照组。

对应能力：CAP-050（人口动态）、CAP-053（生命周期）。

**非目标**：不做田块与作物（JOB-0102）、不做畜群（0103）、不做继承与遗嘱、不做疾病致死
（`life_cycle_system` 的疾病仍是事实不是死因）、不动 `needs_system` 的饿死通道。

## 3. 范围与所有权

**Owned paths**

```
crates/world-sim/src/aging.rs                    （新建）
crates/world-sim/src/systems/aging_system.rs     （新建）
crates/world-sim/src/lib.rs
crates/world-sim/src/state.rs
crates/world-sim/src/change.rs
crates/world-sim/src/applier.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/src/systems/population_system.rs
crates/world-sim/src/systems/occupation_system.rs
crates/world-sim/tests/chronicle.rs
crates/world-sim/tests/registry_validation.rs
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
crates/app-api/src/materialise.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/population/baseline.json
tools/dev/worldctl/src/census.rs
```

**Forbidden paths**

```
assets/content/            （年龄与寿数不是内容定义）
packages/contracts/        （不加投影类型，界面留到 JOB-0107）
apps/studio/               （同上）
crates/world-content/      （同上）
```

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §5（阶段表 0101 行）、§13.3、`crates/world-sim/src/labour.rs`
的 `Role` 同位表注释（为什么不再往 `Being` 加字段）。

不可违反的不变量：

1. **不往 `Being` 加字段**：全仓约 150 处 `Being { .. }` 字面量，加必填字段等于全部翻改。年龄住同位表
   `Society.lives: BTreeMap<EntityId, Life>`，缺席按成年人算（否则开局谁都不能生育、不能上工）。
2. **年龄与寿数一次写完**：合成一条 `SetBeingLife { age_days, lifespan_days }` 写绝对值。分两条写会出现
   「长了一岁但寿数还是旧的」半条记录，写绝对值则重放不会加两遍。
3. **抽签与 tick 无关**：寿数与起始年龄用 `RngScope::new(world_seed, SYSTEM_ID, Tick::ZERO)`，同一个人
   在任何 tick 被第一次看到都得到同一条命。
4. **死者不再被写**：已经死掉的人不出现在后续变异里（否则 `SetBeingAlive false` 会重复落）。
5. **寿终的负载与饿死逐字节一致**：8 B tick + 4 B 饥饿度。下游（编年史、丧亲、法律、体育）不需要
   知道这个人是怎么死的。
6. **一个系统只写一张表**：`aging_system` 只写 `Society`（`lives` 与 `alive`）；「孩子不上工」由
   `occupation_system` 用 `aging::can_work` 读，「过育龄不生育」由 `population_system` 用
   `aging::fertile_at` 读。
7. **每个阶段要能在没有该实体的世界空转**（D7）：没有活人时这个系统什么都不写。

## 5. 行为提取

| 输入 | 期望行为 |
| --- | --- |
| 一个从未见过的活人 | 发一条 `SetBeingLife`，年龄与寿数来自 `(world_seed, 46, Tick::ZERO)` 抽签；当天不再加一天 |
| 一个已知的活人，年龄 30 岁 | 发一条 `SetBeingLife`，年龄 +1 天，寿数不变 |
| 一个年龄 = 寿数的人 | 发 `SetBeingAlive false` + `AppendEvent(being.died)`，负载 12 B |
| 一个已经死掉的人 | 什么都不写 |
| 同一个陌生人，第 1 tick 与第 500 tick 第一次见到 | 得到同一条命（年龄与寿数逐位相同） |
| 两个成年人 + 640 克粮的屋子 | 可以生育（`fertile_at` 数育龄成年人） |
| 两个老人（60 岁）的屋子 | 不生育 |
| 一个 10 岁的孩子 | 不派职业、不领工资 |
| 一张空表（没有活人） | 零变异 |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-sim --lib aging
cargo test -p world-sim --test registry_validation
cargo test -p worldctl --lib
cargo test -p world-sim --test chronicle
cd tests/population; cargo test --test baseline
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-sim/src/aging.rs`：`DAYS_PER_YEAR`(360)、`WORKING_FROM_YEARS`(16)、`FERTILE_FROM_YEARS`(16)、
  `FERTILE_TO_YEARS`(50)、`MIN_LIFESPAN_YEARS`(50)、`MAX_LIFESPAN_YEARS`(90)、`STARTING_AGE_YEARS`(60)；
  `Life { age_days, lifespan_days }` 带 `years/is_spent/is_fertile/can_work/aged`；`draw_lifespan`、
  `draw_starting_age`（12 桶金字塔）、`initial_life`、`newborn_life`、`life_of`、`is_fertile`、`can_work`、
  `fertile_at`；10 条单测。
- `crates/world-sim/src/systems/aging_system.rs`：`aging_system`(46)、`RUN_EVERY_TICKS`=24、6 条单测。
- `crates/world-sim/src/change.rs`：`Mutation::SetBeingLife { id, age_days, lifespan_days }`（ordinal 42）。
- `crates/world-sim/src/applier.rs`：两条臂（校「寿数 1..=90 年、年龄最多超出一年」；落状态）。
- `crates/world-sim/src/state.rs`：`Society.lives`，`SchemaVersion` 13 → 14。
- 冲突表重生成（625 → 628）、六组对照 `state_hash` 重钉、`baseline.json` 重钉、kernel-vectors 与
  物化哈希重钉。
- 验收记录与 docs 更新。

## 8. 风险与回滚点

- 风险：50–90 岁的寿数、16–50 岁的育龄、12 桶的起始年龄金字塔都是估算，没有史料支撑。真实的前工业
  社会婴儿死亡率极高、平均寿命 30–40 岁，本仓不模型化婴儿死亡，所以「平均寿命」会比现实高。
- 风险：起始年龄抽签让「世界开局的人」隐式带着一段没发生过的历史；1000 tick（约 42 天）里几乎没人
  会寿终，所以本轮六组对照的死亡变化主要来自「孩子不再领工资、不再生育」，而不是寿终。
- 风险：`Society.lives` 是一张随人口增长的 `BTreeMap`，每个活人 8 字节；这份开销进 `state_hash` 也进
  快照体积，百万人口量级需要重新评估（当前世界是千人量级）。
- 回滚点：`4f25307`（JOB-0100 绑定提交）。
