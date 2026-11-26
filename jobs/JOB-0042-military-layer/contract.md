# JOB-0042 军事层（CAP-068）施工契约

- **状态**：`completed`（本批施工已完成）—— 能力判定为 **partial**，二者不是同一句话。施工状态看 owned paths / 命令 / 变异是否做完；能力判定看 `docs/06` §1.1 的 CAP-068 现状列。
- **Owner**：主理人（契约、`SchemaVersion`、注册表冲突集、集成、验收）。
- **施工单元**：主理人自做（本批次所有 subagent 派发在启动数秒内失败，零写入，故不再等待）。
- **是否可与其他 job 并行**：no（`crates/world-sim/src/systems/mod.rs`、`lib.rs`、`tests/registry_validation.rs` 三个文件是所有系统共享的，并行必撞）。
- **共享契约变更**：no —— `SchemaVersion` 仍 **5**，`WorldState` 零新增字段，kernel-vectors 与 world-golden 均未重生成。
- **回滚点**：`65b894c`（JOB-0041 绑定提交之后的绿点）。

## Owned paths

```
crates/world-sim/src/military/mod.rs
crates/world-sim/src/military/war.rs
crates/world-sim/src/military/rank.rs
crates/world-sim/src/military/siege.rs
crates/world-sim/src/systems/war_system.rs
crates/world-sim/src/systems/military_system.rs
crates/world-sim/src/lib.rs                      （只加 pub mod military;）
crates/world-sim/src/systems/mod.rs              （pub mod / pub use / ALL_META / default_registry / doc）
crates/world-sim/tests/registry_validation.rs    （registry.len() 与冲突集字面量）
crates/world-sim/tests/military.rs               （新建）
jobs/JOB-0042-military-layer/**
```

## Forbidden paths

```
crates/world-domain/**            （没有新状态、没有新 EntityKind、没有新 StateLens）
crates/world-store/**             （不持久化，全部走既有 Narrative 事实日志）
crates/world-rng/**               （不放新 Purpose）
crates/app-api/**                 （不接产品路径）
apps/studio/src/**                （没有界面）
docs/**                           （由主理人在施工收口后统一改）
tests/kernel-vectors/**           （金样不重生成）
tests/world-golden/**             （金样不重生成）
tests/population/**               （人口基线不动）
```

## 不可违反的不变量

1. **只写 `Narrative`，外加战争真的会杀人这一条。** `war_system` 的 `writes` 是 `&[StateLens::Society, StateLens::Narrative]`——它把 being 翻成 dead，所以声明 `Society` 是诚实的；它也因此与所有其它 society 写者串行（`parallel_safe: false`）。`military_system` 只写 `Narrative`。**不许**为了减少冲突集而缩小 `writes`。
2. **死亡必须成对。** 每杀掉一个 being，同一 tick 必须写一条 `being.died` 事实，载荷 12 字节 = `tick(8) + hunger(4)`（复用 `crate::systems::needs_system::DEATH_PAYLOAD_LEN`）。`alive` 与死亡事实数永不失配——这是 `every_casualty_is_a_being_that_is_actually_dead` 钉住的东西。
3. **按日 / 按月的概率只在日首掷一次。** `if !crate::tick::is_first_tick_of_day(cx.state, now) { return Ok(()) }` 是所有写政治/军事事实的系统共用的闸门；`days_per_year == 0` 必须先早退。
4. **同一对派系不许重复宣战。** `if ledger.is_at_war(*low, *high) { continue; }`。
5. **平手给防守方。** `attacker_holds(first, second)` 是 `first > second` 的**命名函数**，不是裸比较——`>` 与 `>=` 的差别正是「防守方守住」与「攻方永远赢平手」，而运行中的世界无法按需造出平手局面，唯有用这个函数名钉住。
6. **军衔是走上去的，不是跳上去的。** 未受勋者从 `LOWEST_RUNG`（1）入场，之后一天至多一阶；一条 `Rank` 事实 = 一次升阶。
7. **事实的 subject 必须过 `WorldState::has_entity`。** 派系与 being 不在该集合里，所以全世界级军事事实挂在 **最低 region**（`crate::politics::world_subject`）；错误范例是 `Apply(UnknownEntity { aggregate: "event subject", id: EntityId(6646139978924579364519035301401722881) })`。
8. **随机只从 `Purpose::Conflict` 取**（战争掷骰）与 `Purpose::Faction`（关系）。两者都是既有 purpose，不扩 rng 表。

## 验收命令

```
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-main'
cargo test -p world-sim --all-targets --no-fail-fast      # 25 target / 745 passed
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo test -p worldctl --test golden --no-fail-fast        # 4 passed
cargo run -q -p kernel-vectors -- --check                  # 3418 bytes / 44 vectors
cargo run -q -p world-golden -- --check                    # 234 vectors / 33 worlds
just test-population                                       # 四臂 BIT-IDENTICAL
```

## 变异要求

≥ 5 条真红，其中至少一条是 **relaxation 型**（放宽约束换通过）。实际交付 **7/7 KILLED**，证据在 `jobs/JOB-0042-military-layer/_mutations/`（原文另存 `.tmp\mil-mutations\`）。
