# R52 舆论与信息失真 v1：S6-E11、S7-E11 升 D2（r52-opinion-v1）

## 1. 身份与状态

- job_id：`r52-opinion-v1`
- 状态：completed（2026-11-30 收口：全量 207 段 / 4,106 passed / 9 ignored / 1 filtered，`just test-population` 259.3 秒 exit 0，clippy/fmt 全绿）
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R51（`Polity` 合法性是信任的锚点、`PolitySystem` 日频是模板）、R31（玩家命令通道与 `set_civil_law` 的「命令 + 审计事实」先例）、R47（命令载荷定长布局的先例）；无外部决策
- 是否可与其他 job 并行：no；本批改 `WorldState`（新增第 16 段）、`Mutation`、`applier`、`systems/mod.rs`、`PolitySystem`，与任何碰世界状态的批次冲突
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

`S6-E11` / `S7-E11` 从 D1 升 D2：信息不再只是「谁在第几跳知道哪条消息」的事实日志，而是一个**有状态、有命令、有失败路径、能反过来影响政治**的机制——每个区域有信任、传言与失真三个刻度；饥饿、死亡与危机抬高传言；审查压制传言但抬高失真；失真与传言压低信任；信任再把合法性往下拖。

### 对应 capability

- `CAP-129`（新登记）：舆论、审查与信息失真 v1
- 相关旧条目：`CAP-060`（文化/艺术/建筑/节日）、`CAP-061`（宗教）、`CAP-063`（语言/习俗/禁忌）保持原判定（仍 facts-only），不改

### 非目标

- 不做媒体/出版/教育机构实体，不做跨文明传播、语言与文字状态化、文化作品与节日的状态化
- 不做 Studio 新面板；只加 `worldctl info.opinion`
- 不改 `consumption_system` 的抽税（信任只经合法性这一条链影响经济，避免与 R51 遵从率重复计税）
- 不做「传言影响迁徙/生产率/犯罪」——本轮只有信任 → 合法性一条反向耦合
- 死亡压力只看实时事件窗口（约最近 2,000 条事实），跨归档的长期死亡统计不做；写进 `verification.md` 未验证

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-domain/src/version.rs                    （CURRENT 37→38）
crates/world-domain/src/command.rs                    （COMMAND_KIND_SET_CENSORSHIP + 19 字节载荷）
crates/world-sim/src/opinion.rs                       （新建：PublicOpinion/Opinion/Censorship + 纯函数 + 单测）
crates/world-sim/src/state.rs                         （WorldState 末尾追加 public_opinion）
crates/world-sim/src/lib.rs                           （导出 opinion）
crates/world-sim/src/change.rs                        （SetOpinion、SetCensorship 两个变体，序数 66/67）
crates/world-sim/src/applier.rs                       （两个变体的落地与越界拒绝）
crates/world-sim/src/systems/opinion_system.rs        （新建，id 55）
crates/world-sim/src/systems/mod.rs                   （ALL_META 51→52）
crates/world-sim/src/systems/polity_system.rs         （合法性加信任项）
crates/world-sim/src/politics/legitimacy.rs           （apply_trust 纯函数 + 单测）
crates/world-sim/src/command.rs                       （set_censorship 裁决 + 事件）
crates/app-api/src/command.rs                         （请求字段 region/level_bp + 载荷分支）
crates/world-store/src/snapshot.rs                    （SUPPORTED_SCHEMA_VERSIONS 38、探测 39）
crates/app-api/src/materialise.rs                     （REALISTIC_EARTH_SEED_ONE_STATE_HASH 重钉）
tools/dev/worldctl/src/{cli.rs,commands.rs,census.rs} （--region/--level、info.opinion、核心系统 31）
tests/population/{tests/coverage.rs,baseline.json}    （CORE 29、六臂重钉）
tests/performance/{src/measure.rs,tests/harness.rs}   （52 系统、CommitFacts 5）
crates/world-sim/tests/registry_validation.rs         （52 系统、冲突集）
docs/06、docs/13、docs/14、docs/15、docs/16、AGENTS.md、README.md、HANDOVER.md
jobs/r52-opinion-v1/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-content/**        （内容包）
crates/app-api/src/content/**  （R50 的成果）
apps/studio/**                 （本轮不做 UI）
crates/world-gen/**            （生成器只随 schema 常量同步）
docs/design/**                 （设计原件只读）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**yes**
- `SchemaVersion` 37→38（`WorldState` 末尾追加 `public_opinion` 段），旧快照拒绝；`Mutation` 追加序数 66/67，不重编号；`ALL_META` 51→52；`CommandKind` 追加 `set_censorship`；六条 kernel 向量与六臂基线重钉。

## 4. 输入与约束

- 必读文档：`docs/13` §9、`docs/05`（状态段契约）、`docs/06`（CAP-060/061/063）、`docs/10`（快照格式）、`docs/15` 的 `S6-E11`/`S7-E11` 两行
- 相关 ADR：ADR-0004（核心重写）；本批不新增 ADR（状态段追加是先例做法）
- 当前数据/快照版本：schema 37、`GeneratorVersion` 4
- 不可违反的不变量：
  - `world-sim` 是唯一写者；`world-domain` 不感知 `PublicOpinion`
  - 四个 bp 字段 ≤ 10_000（applier 强制）
  - 全整数、无浮点、无 `pow/sin/cos/ln/exp`；`BTreeMap` 顺序决定遍历
  - 审查命令只改一个区域；未写过的区域读作中性（信任 5,000、传言 0、失真 0、审查 0）
  - 传言事件同一区域一个世界年至多一条
- 未决事项及采用的默认：三组系数与中性值都是作者规则（SEEDED），写进 `verification.md`；无 OPEN 项
- 安全能力：无模型、无网络、无文件；纯内核
- 禁止引入的依赖/技术：不新增 crate；不用浮点；不用 `HashMap` 遍历定序

## 5. 设计摘要

- 模块与依赖边：`opinion.rs`（纯函数）←`systems/opinion_system.rs`（日频 `CommitFacts`）→`Mutation::SetOpinion`；`command.rs` 的 `set_censorship` →`Mutation::SetCensorship` + 审计事实；`PolitySystem` 读 `public_opinion` 的平均信任，经 `legitimacy::apply_trust` 调合法性。
- 状态写者：`OpinionSystem`（每区域三个刻度）、玩家命令（审查级别）。两者都只经 `applier`。
- 新命令/事件/proposal：`set_censorship`（19 字节：schema 1 + region 16 + level 2）；事件 `information.rumor_surge`（12 字节：trust/rumor/distortion 三个 u32）与 `information.censorship_changed`（4 字节：旧/新 u16）。
- 失败与降级：区域不存在 → `UNKNOWN_REGION`；级别 > 10_000 → `CENSORSHIP_OUT_OF_RANGE`；载荷长度/schema 不对 → `MALFORMED_COMMAND`；空世界（无区域）不写任何事实。
- 性能规模与最坏输入：每日一次 O(活人数 + 区域数 + 事件窗口)；28 人 365 天 = 365 次；1000 人 41 天 = 41 次。
- 回滚方案：回滚本批提交，schema 38→37。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `information.rs` 的消息账本 | 只有「谁在第几跳知道」，没有舆论 | 每区域 `trust/rumor/distortion` 三个可变态 | `a_neutral_world_writes_nothing`、`a_starving_region_gets_rumor` |
| `customs.rs` 的区域纯函数 | 习俗不可变 | 本批不动；舆论另立一段，不改习俗 | `docs/15` gap 写明 |
| R51 的 `legitimacy.rs` | 合法性只看饥饿/税负/财政 | 追加信任项 `(trust−5,000)/100`，单日 ±50 | `trust_below_the_neutral_drags_legitimacy_down` |
| R31/R47 的命令通道 | 三条 R31 命令 + 一条 R47 命令 | 新增 `set_censorship`，载荷 19 字节 | `a_censorship_command_changes_one_region` |
| `polity.legitimacy_crisis` | 危机事实 | 危机给所有区域 +500 传言压力 | `a_crisis_adds_rumor_pressure` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：饥饿区域传言上升；审查抬高失真、压低传言；信任向合法性靠拢；危机抬高传言；命令改一个区
- 边界/失败：四值 clamp 0/10_000；区域不存在拒绝；级别越界拒绝；重复传言事件被一年窗口抑制；空世界不写
- 确定性/golden：kernel-vectors 重生成（schema 38）
- 回放/存档：28 人一年 replay `first_divergence=null`、1000 人 1,000 tick replay 无分叉；旧 schema 37 快照拒绝
- 权限/安全：无
- UI/E2E：无（本轮无 UI）
- 性能：`just test-population` 记录秒数

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --lib opinion::
cargo test -p world-sim --lib systems::opinion_system
cargo test -p world-sim --lib command::
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just test-population
worldctl info --world-dir <28 人一年>
worldctl command --world-dir <dir> --kind set_censorship --region <id> --level 10000
```

### 完成定义

- `CAP-129` 有真实入口（`worldctl info.opinion`、`worldctl command --kind set_censorship`）与证据（28 人一年 + 1000 人 1,000 tick + 审查世界 + 传言世界）
- schema 38、旧快照拒绝、kernel-vectors 与六臂基线重钉
- `verification.md` 已写实测/推断/未验证/偏差
- 未完成项（媒体实体/跨文明传播/文化状态化/死亡长期窗口）写进非目标与 `docs/15` 的 gap

## 7. 风险与恢复

- 主要风险：信任 → 合法性 → 遵从率 → 抽税 → 国库的二级耦合可能让六臂计数移动
- 失败检测：六臂 alive/births/deaths 变化超 band；28 人一年出现非零传言/失真（应为 0）
- 回滚步骤：`git revert` 本批提交 + schema 回 37
- 备份/数据恢复：无需
- 需要人工确认的门：若六臂 band 需要放宽，先停下来问用户（不得自行放宽）

## 8. 交接

- 完成后哪些路径供下一 job 使用：`PublicOpinion` 的三个刻度、`opinion_system` 的日频钩子、`set_censorship` 命令形状
- 下一 job 入口：R53 台账终局；之后若做文化 v1（习俗/节庆）可复用「日频状态 + 派生系数」的形状
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate
