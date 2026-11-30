# R16 死亡原因账本契约

- 状态：passed（R16 范围，2026-11-28）
- 开工：2026-11-28
- 依赖：R15（`jobs/r15-real-death`）
- 是否可与其他 job 并行：no。原因：会改所有生产 `being.died` 的系统与六臂 `state_hash`，必须等 R15 基线落定后串行。

## 1. 目标

在**不改变 `being.died` 12 字节 payload、不升 `SchemaVersion`** 的前提下，让每一条生产死亡都同时留下一个显式、可机读的原因事实：

```text
being.died          tick(8) + hunger(4)        // 12 B，保持原样
being.death_cause   cause(1)                   // 1 B，新事件
```

两条事件的 `subject`、`tick`、`EventActor::System` 相同，且在同一个 `ChangeSet` 里紧邻追加。现有消费者（chronicle / life / information / sports / app-api）继续读 `being.died`，不需要辨认新事件；需要死因的查询按 subject + tick 关联。

### 对应 capability

- `CAP-050` 人口与死亡：死亡从“只有 actor 通道”补到“有显式原因码”。
- 设计格：`S6-E7`。

### 非目标

- 不改 `being.died` payload 长度，不改 `DEATH_PAYLOAD_LEN`，不升 `SchemaVersion`。
- 不把死因合并进 `seir.died`；SEIR 仍按 R15 口径独立，`seir.died` 不翻 `alive`、不计 chronicle `deaths`。
- 不做分年龄生育、婴儿/孕产妇死亡、疾病/意外概率细分；年龄别表仍是**全因**年率。
- 不改 `ExplorationSystem` 的默认关闭；地下城死因只在显式 `with_automatic_expeditions(true)` 下可达。
- 不改 UI、金样生成器、world-gen 输出。

## 2. 范围与所有权

### Owned paths

```text
crates/world-sim/src/death.rs                         # 新模块：DeathCause、事件构造与单测
crates/world-sim/src/lib.rs                           # pub mod death
crates/world-sim/src/systems/needs_system.rs          # 饥饿死亡追加 cause
crates/world-sim/src/systems/aging_system.rs          # 寿终/年龄别自然死亡追加 cause
crates/world-sim/src/systems/war_system.rs             # 战死追加 cause
crates/world-sim/src/systems/exploration_system.rs    # 探险死追加 cause
crates/app-api/src/history.rs                         # 事件标签
crates/world-sim/tests/exploration.rs                  # 断言探险 cause
crates/world-sim/tests/military.rs                     # 断言战死 cause
jobs/r16-death-cause/*                                # 本批证据
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/15-144-grid-audit.csv
tests/population/baseline.json
AGENTS.md
HANDOVER.md
README.md
crates/world-sim/CALIBRATION.md
```

如果现有测试文件名与上表不同，以实际存在的测试文件为准；只改与死亡断言直接相关的文件，不为通过门禁而改无关断言。

### Forbidden paths

```text
crates/world-domain/src/version.rs        # SchemaVersion 不变
crates/world-gen/**                       # 生成器不变
crates/world-store/**                     # 归档格式不变
apps/studio/**                            # 本批不接 UI
crates/world-sim/src/state.rs             # 不加状态字段
crates/world-sim/src/systems/chronicle_system.rs  # deaths 仍只数 being.died
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**否**。
- 新增事件 kind `being.death_cause`；它不进入类型化快照布局，旧快照不因缺它而拒读。
- 是否改变 `state_hash`：**会**。只要世界发生过死亡，`Narrative` 里多一条事件，`state_hash` 就会移动；默认年 0 死亡，默认年哈希应保持 `cd118a8b…` 不变。
- 六臂基线：`trade_off` 有 248 条死亡，必须重钉；其余 5 臂 0 死亡，理论上哈希不变，但实测后以实测为准。

## 3. 输入与约束

- 必读：`AGENTS.md`、`docs/13` R15、`docs/09` OPEN-44、`docs/06` CAP-050、`docs/10` 快照/传输。
- 当前数据/快照版本：`SchemaVersion` 25（R16 不升）。
- 不可违反：`world-sim` 是唯一写者；事件只能走 `Mutation::AppendEvent`；同一 change set 里同一字段不得写两次；事件序列仍由 applier 统一分配。
- 未决事项：OPEN-44 的“显式死因”只做到**原因码**，不做概率模型；若要改 `being.died` payload 或增加疾病/意外通道，另开批次。
- 安全能力：无模型、无网络、无文件路径输入。

## 4. 设计摘要

### 原因码

| 码 | `DeathCause` | 含义 | 生产点 |
| --- | --- | --- | --- |
| 0 | `Unknown` | 旧事件/无法分类 | 解码兜底，不生产 |
| 1 | `Hunger` | 饥饿达到阈值 | `NeedsSystem` |
| 2 | `OldAge` | 到 `lifespan_days` 寿终 | `AgingSystem` |
| 3 | `Natural` | 年龄别全因死亡率抽中 | `AgingSystem` |
| 4 | `War` | 战斗伤亡 | `WarSystem` |
| 5 | `Exploration` | 地下城致命结果 | `ExplorationSystem` |
| 6 | `Disease` | 预留给 SEIR 合并，本批不生产 | — |

`DeathCause::code()` 写进 1 字节 payload；`DeathCause::as_str()` 只用于文档/测试/未来 UI，不写进事件。

### 事件构造

`death::append_death_cause(out, system, subject, cause)`：

1. `KindId::new("being.death_cause")`；
2. `Payload::new(vec![cause.code()])`；
3. `EventDraft::new(kind, EventActor::System(system), subject)`；
4. `out.push(Mutation::AppendEvent { draft })`。

调用点必须紧跟在 `being.died` 的 `AppendEvent` 之后。这样事件序列是 `death_seq, death_seq+1`，但不依赖具体序列号；查询只按 subject + tick。

### 失败与降级

- `KindId` 解析失败会让整个系统返回 `SystemError::InvalidChange`，该 tick 不提交；不会出现“死亡已翻 alive 但没有 cause”的半事实。
- 旧事件没有 cause 时，读取方按 `Unknown` 处理；不补造历史。
- 非生产路径（测试手工 append `being.died`）可以没有 cause；`death_cause` 测试只针对生产系统。

### 性能

每条死亡多 1 个事件、1 字节 payload。六臂最大 248 条死亡，增量可忽略；默认年 0 死亡，零增量。

### 回滚

删除新模块、五处 `append_death_cause` 调用与测试；`being.died` 与 `SchemaVersion` 未动，回滚不需要迁移。已写入的 `being.death_cause` 旧事件在回滚后会被当作未知 kind 忽略。

## 5. 行为提取表

| 来源证据 | 可观察行为 | 新契约 | 测试 |
| --- | --- | --- | --- |
| `needs_system.rs` 饥饿阈值 | 翻 `alive=false` 并发 12B `being.died` | 再发 `being.death_cause[Hunger]` | `death_cause` / needs 单测 |
| `aging_system.rs` 年龄别抽签 | 翻 `alive=false` 并发 `being.died` | 再发 `Natural` | aging 单测 |
| `aging_system.rs` `is_spent()` | 到寿数翻 `alive=false` | 再发 `OldAge` | aging 单测 |
| `war_system.rs` 战斗伤亡 | 每个死者发 `being.died` | 再发 `War` | military 测试 |
| `exploration_system.rs` `outcome=2` | 深入者死亡发 `being.died` | 再发 `Exploration` | exploration 测试 |
| `seir.died` | 独立事件，不翻 alive | 本批不加 cause；原因码 6 仅预留 | R15 口径不变 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：四种生产死亡各有一条同 subject、同 tick 的 `being.death_cause`，码正确；`being.died` payload 仍 12B。
- 边界：同一 tick 多个死者时，每条 death 都有且只有一条 cause；cause 事件不改变 chronicle `deaths`。
- 确定性：同一 seed 重跑事件序列一致；`state_hash` 只在有死亡的世界移动。
- 回放/存档：默认年 0 死亡，`cd118a8b…` 不变；第二年 3 条寿终带 `OldAge`。
- 六臂：alive/births/deaths 不变，只重钉有死亡的臂哈希；band 不动。
- UI/E2E：不涉及；`app-api` 只加标签。

### 验收命令

```text
$env:TMP = Join-Path $env:LOCALAPPDATA 'wc-test-temp'
$env:TEMP = $env:TMP
cargo test -p world-sim --lib death::tests
cargo test -p world-sim --lib needs_system::tests::a_starving_being_emits_a_death_event
cargo test -p world-sim --lib aging_system::tests
cargo test -p world-sim --test exploration --test military
cargo test --all-targets -- --skip the_child_receives_only_the_variables_the_spec_names
cargo test --manifest-path tests/population/Cargo.toml
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -p world-golden -- --check
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

每项记录真实退出码；`just verify` 若仍被 ruff `.ruff_cache` 阻塞，单独记录，不把它伪装成代码失败。

### 完成定义

- `being.died` payload 仍是 12B，`SchemaVersion` 仍是 25。
- 四个生产死亡系统、五条通道都有 cause；默认年哈希不变，第二年 3 条 `OldAge`；六臂计数不变。
- 全量测试、clippy、fmt、golden、grid audit 通过；`cargo test --all-targets` 的宿主注入变量用例用 skip 记录，不冒充全绿。
- `verification.md` 写实测/推断/未验证/偏差。
- 显式死因概率模型、`seir.died` 合并、分年龄生育仍不冒充完成。

## 7. 风险与恢复

- 主要风险：新增事件改变所有有死亡世界的 `state_hash`，六臂基线需重钉；旧 `being.died` 消费者若把“事件数”当死亡数会多算——本批只改 `app-api` 标签，不改 chronicle 计数。
- 失败检测：死亡事件与 cause 事件不成对、cause 码越界、`being.died` payload 变长、默认年哈希移动（无死亡却移动）。
- 回滚：见设计摘要；无 schema 迁移。
- 人工确认门：若要把 cause 写进 `being.died` 本体，必须另开批次并改 `SchemaVersion`，不在本批偷偷做。
