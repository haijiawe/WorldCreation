# JOB-0046 — Agent 场（CAP-058）验收记录

> 判定：**partial**。CAP-058 在旧工程里是「人人皆主角的多主体推演」：`AgentEngine`（276 行）
> 调度 `agentModel.ts`（1,996 行）生成并回放一整个王朝世界。本批只交付了那条链路**最上游的一层**：
> 一个主体「能做什么、想做什么、最后落到内核的哪个动作」，全部纯逻辑、零 IO、零状态。
> 没有系统、没有提案通道接线、没有王朝推演、没有界面（见 §7 与 §9）。
> **不得**据本文件把 CAP-058 判为 `complete`——施工本身已完成，能力仍是「部分」。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`7e1196d`**「Land JOB-0046: the agent field chooses in the world's vocabulary」 |
| 前一个绿点 | `5a08b74`（JOB-0045 收口，28 target / 870 passed / lib 612） |
| 起始 HEAD | `5a08b74` |
| 变更规模 | ****24 files changed, 9,774 insertions(+), 4 deletions(-)**（3 个新源文件 + 1 个新测试 + lib.rs 一行 + 四份 docs/README + 两个 job 文档 + 12 份变异证据）** |
| 验收提交时整仓 | 见 §3 |
| 判定 | **partial**（CAP-058；施工本身已完成，能力仍是「部分」） |

## 1. 交付了什么

### 1.1 新增模块（`crates/world-sim/src/agentfield/`）

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---:|---:|---:|---|
| `mod.rs` | 6,695 | 124 | 2 | 常量（`MIN_AFFORD_BP` / `ACTION_BASELINE_BP` / `MAX_ACTIONS`）、`PRODUCIBLE_INTENTS`、re-export |
| `field.rs` | 35,246 | 1,039 | 8 | 六张闭集表（`Drive`/`Capability`/`AffordTag`/`ObjKey`/`OpKey`/`Primitive`/`LostIntent`）、`Drives`/`Caps`、`old_intent`、`derive_intent`、`lost_intent` |
| `choice.rs` | 12,911 | 279 | 7 | `Action`、`score_of`、`afford_bp`、`openness`、`generate_actions`、`best_action`、`best_intent` |

合计 **17 条单测**（`mod` 2 / `field` 8 / `choice` 7）。

**这不是一个系统**：没有 `System` 实现、没有 `META`、没有 `SystemId`、不注册。系统数仍 37，冲突集仍 523。

### 1.2 集成测试（`crates/world-sim/tests/agentfield.rs`，16,845 B / 415 行 / 13 test）

| 测试 | 钉住什么 |
|---|---|
| `no_pair_of_object_and_operation_can_escape_the_kernel_vocabulary` | 42 组合全部落在 5 个内核意图上，且 5 个都可达 |
| `an_actor_without_the_primitive_cannot_consider_the_deed` | 六个操作 × 七个对象全为 0 门槛；`best_action` 返回 `None` 而不是假兜底 |
| `the_drive_table_decides_the_choice_while_the_capabilities_stay_fixed` | 六个驱动至少 3 种不同首选；只想要安全感的主体永不选择 `seize` |
| `the_whole_old_vocabulary_is_kept_and_the_loss_is_named` | 15 = 1(Idle) + 3(Rest) + 4(Forage) + 5(Socialize) + 2(Move)，逐组比对 |
| `the_same_actor_reaches_the_same_choice_twice` | 同输入八次重算完全相等（复现保证） |
| `the_shortlist_is_the_best_eight_not_the_first_eight` | **独立重算前八名**再比对，并断言「生成序前八 ≠ 分数前八」 |
| `every_deed_that_is_offered_is_one_the_actor_could_actually_carry_out` | 6×6 驱动/能力组合下，每条被推荐的动作既过 afford 门槛、意图也在内核闭集里 |
| `an_open_object_is_easier_to_act_on_than_a_closed_one` | `self` 8000 > `throne` 4000；每个对象的开放度都在 `(0, 10000]` |
| `the_score_is_the_old_formula_multiplied_through` | 两个极值下的整数算式 |
| `the_primitive_table_covers_every_operation_the_vocabulary_names` | `read` 无对应操作（旧表就没有）；七个标签由 `Thing` 运行时提供，不由 `OBJECTS` 覆盖 |
| `the_old_intent_table_is_the_old_switch` | 十四个分支逐条比对旧 switch |
| `a_being_identifier_is_the_only_thing_the_caller_has_to_supply` | 本层不读世界；同一 `(drives, caps)` 对任何 being 给出同一答案 |

## 2. 为什么是纯逻辑而不是系统

| 若做成系统 | 代价 |
|---|---|
| 加 `SystemId 38` + `META` | 冲突集 +N，而它**不写任何 lens**——一个只读不写的系统在 lens 冲突表里是零贡献，只会让表膨胀 |
| 往 `Narrative` 写「某人本来想做什么」 | 那是**想法**，不是事实。JOB-0044 已确立「锚点必须是能影响的动作」，同理这里产出的应是**动作**，而动作的落点已经存在：`Mutation::SetBeingIntent`（唯一两个合法作者是 `SYSTEM_PROPOSAL_INTAKE` 与 `SYSTEM_COGNITION`） |
| 直接写 `SetBeingIntent` | 越权。内核明写只有那两个作者能写意图，本批不碰这条纪律 |
| 做成纯函数 | 任何消费者（认知系统、提案通道、投影、测试）都能按需调用，且**可复现**（没有 rng 就没有帧序依赖） |

## 3. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **29 target / 900 passed / 0 failed / 0 ignored**（基线 28 / 870；lib **620**，`tests/agentfield.rs` **13**） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | **0** |
| `cargo fmt -p world-sim -- --check` | **0** |
| `cargo run -q -p kernel-vectors -- --check` | `OK (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo test -p worldctl --test golden` | **4 passed** |

两条金样都**没有重生成**：本批没有改任何被金样覆盖的语义（事实上没有改任何状态）。

## 4. 行为证据

### 4.1 投影是全的，而且落进内核的闭集

`no_pair_of_object_and_operation_can_escape_the_kernel_vocabulary` 走遍 7 × 6 = 42 个组合，
断言每个结果都在 `BeingIntent::ALL` 里且五个意图全部可达。这是 CAP-058 验收的正面证明：
**agent 的自由在「选什么对象、用什么操作」上，不在「能做什么动作」上。**

### 4.2 有损是被点名的，不是被隐瞒的

15 个旧意图 → 5 个内核意图，分布由测试逐组钉死：

| 内核意图 | 吸收的旧意图 | 条数 |
|---|---|---:|
| `Idle` | loyal | 1 |
| `Rest` | hedge, fortify, shelter | 3 |
| `Forage` | amass, seize, hoard, plunder | 4 |
| `Socialize` | ally, relief, petition, critique, collude | 5 |
| `Move` | rebel, defect | 2 |

`Move` 是最薄的一级（只有两种「投奔」），这一点写进了模块文档的表格里，测试直接断言
`lost_intent(BeingIntent::Move) == vec![Rebel, Defect]`——如果哪天这条变了，文档必须跟着改。

> 断言里 `Forage` 的顺序是 **`Amass, Seize, Hoard, Plunder`**（旧码值序：amass=2, seize=7,
> hoard=11, plunder=14），不是散文序。我第一版按散文序写，测试报
> `left: [Amass, Seize, Hoard, Plunder] right: [Amass, Hoard, Seize, Plunder]` 才纠正。

### 4.3 能力门槛是真的，而且没有假兜底

`an_actor_without_the_primitive_cannot_consider_the_deed`：一个 `Caps::none()` 的主体，
42 个组合的 afford 全是 0，`generate_actions` 空，`best_action` 返回 `None`。

旧引擎在这里有一个兜底：`if (!scored.length) return { obj: 'self', op: 'hold', label: '守根基',
afford: 0.5, ... }` ——它给一个**什么都不会做的主体**伪造了一个可行的动作。变异 M7 把这个兜底
加回来，`best_action` 立刻返回 `Some`，测试红。**「做不到就说做不到，而不是编一个能做的」**
是本层与旧引擎最实质的一条差别。

### 4.4 驱动表是承重的

`the_drive_table_decides_the_choice_while_the_capabilities_stay_fixed`：能力固定、六种驱动，
至少 3 种不同首选。并且专门断言「只想安全的主体永不选 `seize`」——那个操作的风险是 4500 基点，
如果风险项没进分数，安全型主体会毫不犹豫地抢。变异 M4（删掉风险项）被
`the_score_falls_with_risk_and_rises_with_appeal` 抓住。

### 4.5 短名单是「最好的八个」而不是「前八个」

`the_shortlist_is_the_best_eight_not_the_first_eight` 独立重算一遍前八名再和
`generate_actions` 的输出比对。生成序是 object-major，所以**生成序前八条全部来自 `self`（6 条）
与 `throne`（2 条）**，而按分数排的前八名里有 `people`、`retainers` 这些靠后的对象；测试额外
断言 `prefix != expected`，让这条臂自证它测的是顺序而不是内容。

变异 M6（先截断再排序）第一轮**存活**，因为原断言只有「列表是降序的」——截断后重排也降序。
补上这条独立重算后立刻被杀。

### 4.6 同输入必得同输出

`the_same_actor_reaches_the_same_choice_twice` 连算八次比对。本层没有 rng 参数、没有时钟、
没有浮点、没有 `HashMap`，所以这不是"运气好"，而是结构上不可能不同。

这条与旧引擎的差别是**刻意的**：旧 `chooseAction` 每次打分都加 `noise(rng, ...)`。要复现，
噪声的密钥必须来自本层之外；与其在本层里藏一个不可复现的抽样，不如让调用方用变驱动来制造差异。

## 5. 变异

驱动器 `_mutations/driver.py`（`finally` 无条件还原 + 逐文件 SHA-256 核对）。
pristine 前缀：`mod=24a8adafdf68344c`、`field=4dcca6488aecd10f`、`choice=3a984ec81425bfb3`、
`tests=e6725825086ec019`。

| # | 变异 | 类型 | 结果 | 抓捕者 |
|---:|---|---|---|---|
| M1 | 造反/投奔投影成 `Socialize` 而不是 `Move` | 语义 | **KILLED** | `agentfield::field::tests::the_projection_reaches_every_kernel_intent` |
| M2 | 投影忽略标签（永远按空标签算） | 语义 | **KILLED** | `a_seat_is_asked_for_and_a_border_is_plundered` 等三条 |
| M3 | 删掉能力门槛 | relaxation | **KILLED** | `agentfield::choice::tests::a_capable_actor_considers_many_deeds_and_a_hopeless_one_considers_none` |
| M4 | 分数里删掉风险项 | relaxation | **KILLED** | `the_score_falls_with_risk_and_rises_with_appeal` |
| M5 | 删掉 +0.3 的基线诉求 | 语义 | **KILLED** | `the_score_is_the_old_formula_multiplied_through` |
| M6 | 先截断再排序 | 语义 | **KILLED**（第二轮） | `the_shortlist_is_the_best_eight_not_the_first_eight` |
| M7 | 无路可走时伪造 `{self, hold}` 兜底 | relaxation | **KILLED** | `a_capable_actor_considers_many_deeds_and_a_hopeless_one_considers_none` |
| M8 | 所有对象开放度相同 | 语义 | **KILLED** | `an_open_object_is_easier_to_act_on_than_a_closed_one` |
| M9 | 平手顺序反转 | 语义 | **KILLED** | `ties_are_broken_by_declaration_order` |

**9/9 KILLED、0 SURVIVED、0 BUILD ERROR、0 MISS**。四个文件
`final restore byte-identical: True`，`post-restore exit 0: True`。
证据在 `_mutations/`（12 份）。

### 5.1 第一轮 8/9：一条弱断言

M6 存活，因为原断言只检查「列表降序」。**截断后重排仍然是降序**，所以两种实现都能过——
断言看着覆盖了排序，实际只覆盖了"最后是降序"这个弱性质。修法是独立重算前八名，
并额外断言生成序前八 ≠ 分数前八，让这条臂带上自我校验。

### 5.2 三条教训

1. **"输出有序"不是"排序发生在截断前"**。要证明一个操作在另一个之前发生，必须让两种顺序给出不同结果。
2. **同一个投影的目标被换掉时，要有一条"意图全集都被覆盖"的臂**。M1 把两条映射到同一个意图后，
   不是断言某一条出错，而是 `Move` 变成不可达——这类缺陷只有穷举像集才抓得到。
3. **旧引擎的兜底值往往是错的**。`{self, hold, afford: 0.5}` 把一个不会做事的主体伪装成能做事的，
   本批把它换成 `None`，并让变异 M7 把它加回来验证这条拒绝是有效的。

## 6. 与前序 job 的关系

- **JOB-0009**（心智与叙事）确立了 `Goal` 与 `decide_intent_with`。本层**不取代**它：认知系统仍
  按饥饿/困倦/归属决定动作，本层提供的是"当主体有更多选择时它会更想要什么"的另一套判据。
  两者目前没有接线（§8 第 1 条）。
- **JOB-0044**（舞台层）的教训被直接继承：`fate.anchor_due` 挂错主体、年闸门漏日闸门。本批是纯函数，
  没有主体可挂、没有节拍可漏——但 §4.5 那条弱断言与 JOB-0045 的 M1 是同一种病，两次都靠"让两种
  实现给出不同结果"才治好。
- **`crates/world-sim/src/proposal.rs`** 的非注册通道 `SYSTEM_PROPOSAL_INTAKE`（id 1000）与
  `subject_fingerprint` 是本层**未来**的接线点：提案通道要求 `context_hash`，而本层是纯函数，
  正好适合在生成提案时算指纹。
- **JOB-0041/0042** 的「无 region 时惰性」不适用于本层：它不读世界。

## 7. 偏差（recorded deviations）

1. **没有搬 `agentModel.ts` 的 1,996 行**。世家、将领、敌国、难民、因果图、结局判定、
   `protagonistEndings` 都不在本仓。这是一个**范围决定**，不是遗漏：那是一个世界生成器，
   搬进 `world-sim` 等于在世界里再长一个世界。
2. **没有搬 `AgentEngine` 的调度**。它的 `poll`/`tick`/`publish` 是把预演好的历史按年回放到
   旧事件总线；本仓的事件是内核事实，没有"回放一段已算好的历史"这个概念。
3. **六种驱动与六种能力按旧表数值搬运**（`viewOfClan` 等构造器里的具体数字没有搬——那些是世界
   读数，本层不读世界）。
4. **`OBJECTS[].open` 从函数降为常量表**。旧值是世界的函数（王座越弱越"开放"），本层取
   "世界静止时的值"并允许调用方覆盖（`afford_bp` 可被外部缩放）。
5. **`efficiency` 式的自由数值不存在**：`afford`、`appeal`、`risk`、`openness` 全是基点整数。
6. **没有噪声**。旧 `chooseAction` 每票加 `noise(rng, ...)`；本层无 rng（§4.6 说明理由）。
7. **`Primitive::Read` 没有对应操作**。旧 `OPS` 表里就没有纯"看"的操作，本层保留这个洞并记录它。
8. **十七个可作用性标签里有七个不被 `OBJECTS` 覆盖**（`person`/`place`/`item`/`swayable`/
   `impressible`/`holdable`… 的一部分）。旧引擎靠运行时构造的 `Thing` 覆盖它们（人物、地点、器物），
   本批没有 `Thing` 概念，所以这些标签目前**只能被外部调用方使用**。这是一条记录在案的缺口。

## 8. 未验证的东西

1. **没有接线**。没有任何系统、提案通道或投影调用 `agentfield`。它的 13 条集成测试是唯一的消费者。
2. **没有与认知系统对照**。`cognition::decide_intent_with` 与本层可能对同一个主体给出不同答案，
   本批没有做这场对比，也没有规定谁优先。
3. **没有 UI、没有 app-api 路由**。
4. **没有旧引擎等价性验证**。§7 的八条偏差是**阅读**得出的，不是跑对比得出的。
5. **单点输入**。测试用手写 `Drives`/`Caps`；没有从真实世界推导这些值的构造函数。
6. **没有性能取证**。42 个组合的纯整数运算显然不慢，但本批没有测量——**"显然"不是证据**。
7. **Windows only**。无跨平台取证。
8. **`Narrative::events` 无裁剪机制**（本批没有加剧，因为它不写事件）。

## 9. 结论

JOB-0046 的**施工**已完成：`agentfield` 三个模块落地，17 单测 + 13 集成测试全绿，
9/9 变异全红，六条门禁全绿，两条金样未重生成，`SchemaVersion` 仍是 5，系统数与冲突集都没动。

但 CAP-058 的能力判定仍是 **partial**：没有接线、没有与认知系统的对照、没有 UI、没有旧引擎
等价性、没有从世界推导 `Drives`/`Caps` 的构造函数、没有性能取证。据本文件把 CAP-058 判为
`complete` 是错的。
