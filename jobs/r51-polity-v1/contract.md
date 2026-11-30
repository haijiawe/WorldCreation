# R51 政治 v1：合法性、税收遵从与财政危机（S6-E10、S7-E10 升 D2）

## 1. 身份与状态

- job_id：`r51-polity-v1`
- 状态：completed
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R31（`SYSTEM_PLAYER_COMMAND` 与 `treasury_grant`）、R47（`WorldRules.civil` 是「规则可配」的先例）；无外部决策
- 是否可与其他 job 并行：no；本批改 `Polity`（`world-sim/src/state.rs`）、`Mutation`、`applier`、`systems/mod.rs`、`consumption_system`，与任何碰世界状态的批次冲突
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

`S6-E10` / `S7-E10` 从 D1 升 D2：政治不再只是事件日志里的 16 种事实，而是一个**有状态、有失败路径、能被真实世界观测到**的机制——合法性随饥饿率、税负与财政余力每日变化，合法性决定税收遵从率，遵从率直接乘进市场抽税，合法性跌破 2,000 时写一次性危机事实。

### 对应 capability

- `CAP-128`（新登记）：政治 v1——合法性、税收遵从与财政危机
- 相关旧条目：`CAP-065`/`CAP-066`/`CAP-067`（政治事实：任命/考试/复核）保持原判定，不改

### 非目标

- 不做选举、党派竞争、政变、革命、政府形式（共和/君主）切换
- 不做立法程序；`set_civil_law` 仍是命令，不经过议会
- 不做外交/朝代/官僚模块的状态化（`politics/{diplomacy,dynasty,bureaucracy}.rs` 维持 facts-only）
- 不做 Studio 新面板；只加 `worldctl info.polity`
- 不做「合法性影响迁徙/生产率」——本轮只有税收遵从这一条真实耦合，避免一次改太多行为
- 发现的问题（如 `ConsumptionSystem` 同时写 Society 与 Economy 的既有耦合）记录在 `verification.md` 偏差节

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-domain/src/version.rs                    （只改 CURRENT 36→37）
crates/world-sim/src/state.rs                         （Polity 加 4 个字段 + Default）
crates/world-sim/src/change.rs                        （SetPolityStanding、SetTreasuryAtLastDay 两个变体）
crates/world-sim/src/applier.rs                       （两个变体的落地与越界拒绝）
crates/world-sim/src/politics/mod.rs                  （导出 legitimacy）
crates/world-sim/src/politics/legitimacy.rs            （新建：纯函数 + 单测）
crates/world-sim/src/systems/mod.rs                   （ALL_META 50→51、PolitySystem）
crates/world-sim/src/systems/polity_system.rs          （新建）
crates/world-sim/src/systems/consumption_system.rs     （抽税乘遵从率；不再写任何政治字段）
crates/world-sim/src/command.rs                       （treasury_grant 落地时合法性 +100）
crates/world-sim/src/lib.rs                           （若需导出）
tools/dev/worldctl/src/commands.rs                    （info.polity）
tools/dev/worldctl/src/census.rs                      （核心系统数 29→30、缺勤数 +34）
tests/population/tests/coverage.rs                    （CORE 28→29）
crates/world-store/src/snapshot.rs                    （SUPPORTED_SCHEMA_VERSIONS 37、探测数字 38）
tests/kernel-vectors/golden/kernel-vectors.txt        （schema 37 重生成）
tests/population/baseline.json                        （六臂重钉）
docs/06-feature-matrix.md、docs/13、docs/14、docs/15、docs/16、AGENTS.md、README.md、HANDOVER.md
jobs/r51-polity-v1/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-content/**            （内容包与规则）
crates/app-api/src/content/**      （R50 的成果）
apps/studio/**                     （本轮不做 UI）
crates/world-gen/**                （生成器只多一个 schema 常量同步）
docs/design/**                     （设计原件只读）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**yes**
- `SchemaVersion` 36→37（`Polity` 末尾追加 4 个字段），旧快照拒绝；`Mutation` 追加两个序数 64/65，不重编号；`ALL_META` 50→51；`Fingerprint` 与新字段一起进快照；六条 key 向量与六臂基线重钉。

## 4. 输入与约束

- 必读文档：`docs/13` §9、`docs/05`（Polity 契约）、`docs/06`（CAP-065/066/067）、`docs/10`（快照格式）、`docs/15` 的 `S6-E10`/`S7-E10` 两行
- 相关 ADR：ADR-0004（核心重写）；本批不新增 ADR（schema 追加字段是先例做法）
- 当前数据/快照版本：schema 36、`GeneratorVersion` 4
- 不可违反的不变量：
  - `world-sim` 是唯一写者；`world-domain` 不感知 `Polity`
  - 三个 bp 字段 ≤ 10_000（applier 强制）
  - 抽税遵从率乘完后 `tax ≤ tax_on(...)`，不产生负数
  - 合法性公式全整数、无浮点、无 `pow`
  - 危机事实一天最多一条；同一段世界史只发一次（按「最近一个世界年」窗口判定）
  - `treasury` 仍是唯一公共账户；本批不新增货币出口
- 未决事项及采用的默认：无 OPEN 项；「合法性中性值 5,000」「危机阈值 2,000」「回归 20bp/日」是作者设定（SEEDED），写进 `verification.md`
- 安全能力：无模型、无网络、无文件；纯内核
- 禁止引入的依赖/技术：不新增 crate；不用浮点；不用 `HashMap` 遍历定序

## 5. 设计摘要

- 模块与依赖边：`politics/legitimacy.rs`（纯函数）←`systems/polity_system.rs`（日频 `CommitFacts`）→`Mutation::SetPolityStanding` + `Mutation::SetTreasuryAtLastDay`；`systems/consumption_system.rs` 读 `Polity.tax_compliance_bp` 乘抽税；`command.rs` 的 `treasury_grant` 落地时写 +100 合法性。
- 状态写者：`PolitySystem`（合法性/遵从/动荡 + 上一日国库基准）、`command` 裁决（拨款加分）。两者都只经 `applier`；`ConsumptionSystem` 只读遵从率，不再写任何政治字段。
- 新命令/事件/proposal：无新命令；新事件 `polity.legitimacy_crisis`（16 字节：legitimacy u32、starving u32、treasury i64）
- 失败与降级：合法性 0 → 遵从 5,000（税只收一半）、动荡 6,000；危机阈值 2,000；`treasury - treasury_at_last_day ≤ 0`（昨日无净入账）时不判财政余力，只按回归与饥饿走
- 性能规模与最坏输入：每日一次 O(活人数 + 市场数)；28 人 365 天 = 365 次；1000 人 41 天 = 41 次
- 回滚方案：回滚本批提交，schema 37→36

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `state.rs` 的 `Polity { treasury }`（只有国库） | 政治没有独立状态量 | 追加 `legitimacy_bp`/`tax_compliance_bp`/`unrest_bp`/`treasury_at_last_day` | `a_neutral_day_does_not_move`、`a_neutral_world_writes_nothing` |
| `consumption_system.rs` 的 `tax_on(revenue, tax_bp)` | 税全额进国库，与政治无关 | 乘 `tax_compliance_bp / 10_000` | `a_low_compliance_world_collects_only_part_of_the_tax`、`taxing_at_full_compliance_keeps_the_old_number` |
| `politics/bureaucracy.rs` 的 16 种事实 | 政治只是日志 | 合法性每日更新 + 危机事实 | `starvation_lowers_legitimacy_by_the_share_of_hungry_people`、`a_doomed_world_writes_exactly_one_crisis_fact` |
| R31 的 `treasury_grant` | 拨款只改国库 | 同时 +100 合法性（封顶 10,000） | `a_grant_moves_money_out_of_the_treasury`（断言 `legitimacy_bp: 5_100`） |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：合法性随饥饿下降、低税上升、国库余力充足上升；遵从与动荡按合法性派生；拨款 +100
- 边界/失败：合法性 clamp 0/10_000；`SetPolityStanding` 越界拒绝；危机只发一次；`last_tax_income=0` 不除零
- 确定性/golden：kernel-vectors 重生成（schema 37）
- 回放/存档：28 人一年 replay `first_divergence=null`、1000 人 1,000 tick replay 无分叉
- 权限/安全：无
- UI/E2E：无（本轮无 UI）
- 性能：`just test-population` 记录秒数

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --lib politics::
cargo test -p world-sim --lib systems::polity_system
cargo test -p world-sim --lib change::
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just test-population
worldctl info --world-dir <28 人一年>
```

### 完成定义

- `CAP-128` 有真实入口（`worldctl info.polity`）和证据（28 人一年 + 1000 人 1,000 tick）
- schema 37、旧快照拒绝、kernel-vectors 与六臂基线重钉
- `verification.md` 已写实测/推断/未验证/偏差
- 未完成项（无选举/无立法程序/无外交状态）写进非目标与 `docs/06` 的 gap

## 7. 风险与恢复

- 主要风险：抽税乘遵从率会改变 `treasury` → 改变整条经济链（粮食/运输可能移动，六臂 band 可能破）
- 失败检测：六臂 alive/births/deaths 计数变化超 band；28 人一年 `state_hash` 变化但计数守恒
- 回滚步骤：`git revert` 本批提交 + schema 回 36
- 备份/数据恢复：无需（仓库内代码，无外部数据）
- 需要人工确认的门：若六臂 band 需要放宽，先停下来问用户（不得自行放宽）

## 8. 交接

- 完成后哪些路径供下一 job 使用：`Polity` 的四个字段、`polity_system` 的日频钩子、`legitimacy.rs` 的纯函数
- 下一 job 入口：文化层 v1（`S6-E11`/`S7-E11`）可复用「日频状态 + 派生系数」的形状
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate
