# JOB-0042 军事层（CAP-068）验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（CAP-068） |

- **绑定提交**：见 §0（施工完成时写入）
- **判定**：**partial** —— CAP-068 的纯逻辑侧与两个出货系统已交付，但军备只读科技、无 UI、无产品读写路径、旧引擎等价性未验证
- **前一个绿点**：`65b894c`（JOB-0041 绑定提交）
- **回滚点**：`65b894c`

---

## 1. 交付内容

### 1.1 事实种类与载荷长度（全部定长、全部小端）

| kind | 载荷 | 长度 | 写入者 | 含义 |
|---|---|---|---|---|
| `military.war` | pair(16+16)、day(4)、cause(1) | **37** | `war_system` (31) | 宣战 |
| `military.battle` | pair(16+16)、day(4)、intensity(1)、low_won(1)、siege(1)、attacker(4)、defender(4)、casualties(1) | **48** | `war_system` (31) | 一场交战 |
| `military.peace` | pair(16+16)、day(4)、days(2) | **38** | `war_system` (31) | 停战 |
| `military.rank` | being(16)、rung(1)、day(4)、cause(1) | **22** | `military_system` (32) | 一次升/降阶 |
| `being.died` | tick(8)、hunger(4) | **12** | `war_system` (31)，复用 `needs_system` 的常量 | 战死 |

`WarPair = (EntityId, EntityId)`，两个 id 都是 `EntityKind::Faction`，且 `pair.0 < pair.1`（`pair_key` 归一）。`siege` 是 `military.battle` 的一个标志位，不是独立 kind——围攻是交战的一种形态，事实层没有理由为它另开一类。

### 1.2 文件

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---|---|---|---|
| `crates/world-sim/src/military/mod.rs` | 12,677 | 271 | 6 | 常量、字节助手、`army_strength` / `equipment_level` / `combined_power` / `with_battle_roll` / `pair_key` |
| `crates/world-sim/src/military/war.rs` | 34,284 | 896 | 11 | `War` / `Battle` / `Peace` / `WarCause` / `WarIntensity` / `WarLedger` / `casualties_for` |
| `crates/world-sim/src/military/rank.rs` | 18,668 | 505 | 9 | `Rank` / `RankCause` / `RankLedger` / `rank_of_merits` / `next_rank` / `previous_rank` |
| `crates/world-sim/src/military/siege.rs` | 11,148 | 306 | 5 | `Siege` / `SiegeOutcome` / `SiegeLedger` / `succeeds` / `requirement` |
| `crates/world-sim/src/systems/war_system.rs` | 16,784 | 429 | 3 | **id 31**，`ResolveDomains` / `EVERY_TICK` / writes `[Society, Narrative]` |
| `crates/world-sim/src/systems/military_system.rs` | 6,991 | 173 | 3 | **id 32**，`ResolveDomains` / `EVERY_TICK` / writes `[Narrative]` |
| `crates/world-sim/tests/military.rs` | 16,808 | 456 | 6 | 集成测试（`advance_once` + 真实注册表） |

合计源码 **2,580 行 / **37** 单测**（`military` 四模块 6+11+9+5 = 31，两个 system 各 3 = 6），集成 **456 行 / 6 条**。注册表 `ALL_META` 30 → **32**，预期冲突集 288 → **352**。

### 1.3 为什么是事实不是字段

`WorldState` 没有加任何字段（`SchemaVersion` 仍 5），因为军事层的每一项都是**可从日志折叠的派生量**：

| 旧引擎字段 | 新实现 |
|---|---|
| `faction.power` 加减 | `crate::politics::power_score(state, faction)`（从成员与装备折叠） |
| `military.totalStrength` | `military::army_strength(state, faction)` |
| `FactionEquipmentRecord.equipmentLevel` | `military::equipment_level(state)` = `civilization.discovered.len()` 夹到 5 |
| `beingRanks.warMeritCount` | `rank::merits_of(battles_won, rung)` |
| `activeWars[]` | `WarLedger::fold(state)` |

代价写清楚：加字段等于升 `SchemaVersion` 5 → 6，并重生成 44 条 kernel-vectors、234 个 world-golden、四臂人口基线；收益是金样一条未动、人口基线逐位不变。

**丢掉的**：`TroopType` 与 `COUNTER_BONUS`（没有兵种字段，`4 兵种 × 1.5 克制` 无处可挂）、`controlledByFaction`（`Location` 没有 owner 字段，故 `TERRITORY_CHANGE_PROB=0.3` 的领地易主无处可写）、`loc.population` 的战损百分比（改为**杀具名 being**，因为 `Location` 没有人口字段）。

---

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | `13fed6b` |
| 前一个绿点 | `65b894c`（JOB-0041 绑定提交） |
| 整仓门禁 | 166 target / **2943 passed** / 0 failed / 8 ignored（`13fed6b` 上的实测） |
| 六条门禁 | `just verify` exit 0 · `cargo test --workspace --all-targets` exit 0 · `just test-replay` 4 passed · `just test-fault-injection` **`result=PASS windows=3/3`** · `just test-population` exit 0（四臂 BIT-IDENTICAL）· `just test-e2e-rebuild` **`E2E SMOKE: PASS`**（`ready_in=0.69s`、`freshness=ok`） |
| `SchemaVersion` | 仍 **5**（`WorldState` 零新增字段） |
| 金样 | kernel-vectors 3418 B / 44、world-golden 234 / 33 —— **均未重生成** |

---

## 2. 门禁（全部亲手跑，全部 exit 0）

```
cargo test -p world-sim --all-targets --no-fail-fast   -> 25 target / 745 passed / 0 failed
    lib 516 · applier_validation 4 · chronicle 10 · cognition 27 · customs 10 · determinism 3
    economy 13 · events 3 · information 10 · law 8 · military 6 · nature 9 · politics 7
    population 16 · proposals 10 · registry_validation 10 · religion 10 · scheduling 3
    session_persistence 16 · social 15 · society 20 · sports 10 · systems_load_bearing 2
    tick_outcome 4 · trade 3
cargo clippy -p world-sim --all-targets --all-features -- -D warnings   -> exit 0
cargo fmt -p world-sim -- --check                                       -> exit 0
cargo test -p worldctl --test golden --no-fail-fast                     -> 4 passed
cargo run -q -p kernel-vectors -- --check                               -> 3418 bytes, 44 vectors
cargo run -q -p world-golden -- --check                                 -> 234 vectors, 33 worlds
cargo test --workspace --all-targets --no-fail-fast                     -> 166 target / 2943 passed / 8 ignored
just verify                                                             -> exit 0 (studio 332, contracts 27)
just test-replay                                                        -> 4 passed
just test-fault-injection                                               -> result=PASS windows=3/3 repeats=1
just test-population                                                    -> exit 0 / 28.1 s, four arms bit-identical
just test-e2e-rebuild                                                   -> E2E SMOKE: PASS ready_in=0.69s freshness=ok
```

基线（`65b894c`）是 24 target / 702 passed / lib 479。本 job 净增 **43 条**：lib +37（`military` 四模块 31 条单测 + 两个 system 各 3 条）+ 新 target `tests/military.rs` 6 条。逐 target 对账见 §4。

**两条金样未重生成**，四臂人口基线逐位不变（军事层不在 census 的 registry 里：那份注册表是 15 核心 + movement/trade，不含 28..32）。

`just test-e2e-rebuild` 在新树上重跑过（`apps\studio\src-tauri\target` 的陈旧二进制会触发
`ambiguous-artifact`，必须先删；本 job 期间没有加任何宿主命令，所以它证明的仍然只是「宿主能起、
`list_worlds` 能往返、能干净退出」，**不能**证明军事层出现在界面上——那条路径根本不存在。

---

## 3. 行为证据

### 3.1 交战必须真的杀人，且死亡事实与 `alive` 必须对账

`every_casualty_is_a_being_that_is_actually_dead` 断言三件事同时成立：`sum(battle.casualties) == being.died 事实数 == 80 - alive`。这条是「只写 `Society` 就要诚实」的唯一工程证据——`war_system` 的 `META` 声明它写 `Society`，而它真的写了。

### 3.2 伤亡是「上场人数的十分之一」的分数

`the_casualty_count_is_the_documented_fraction`：10 人 Border（`casualty_scale_bp=6_000`）→ **1**；0 人 → **0**；500 人 Total（`15_000`）→ `MAX_CASUALTIES_PER_BATTLE`（8）。判据是 `casualties_for(members, scale_bp, share_bp) = fielded × scale × share / 10^12`，`fielded = members × FIELDED_SHARE_BP / BP_SCALE`。

### 3.3 平手给防守方

`an_even_field_is_held_by_the_defender`：`attacker_holds(700, 700) == false`、`(701, 700) == true`、`(699, 700) == false`。这条把 `>` 与 `>=` 的差别从「无法按需复现的运行时巧合」变成可断言的纯函数。

### 3.4 不能出兵就必须停战

`a_house_that_cannot_field_an_army_makes_peace`：派系成员少到 `WAR_MIN_MEMBERS`（2）以下时，`war_system` 在日首直接写 `Peace`，不等疲劳掷骰。

### 3.5 军衔只由战功、一天一阶、从最低阶入场

`merit_is_the_only_way_up_and_a_promotion_walks_one_rung`（20 天）：①每条记录的 `cause` 都是 `RankCause::Merit`；②对每个出现过的 being，**首条记录的 `rung` 必须是 1**；③同一 being 的 rung 序列排序后必须逐级 +1；④同一 being 同一天不许有两条记录；⑤**已死的 being 不许在其死亡当日之后受勋**。

---

## 4. 逐 target 对账（基线 → 本次）

| target | 基线 `65b894c` | 本次 | 差值 |
|---|---|---|---|
| lib | 479 | **516** | +37（`military` 四模块 31 条单测 + 两个 system 各 3 条） |
| `tests/military.rs` | — | **6** | +6（新 target） |
| 其余 23 个 target | 与基线相同 | 相同 | 0 |
| **合计** | **702 / 24 target** | **745 / 25 target** | **+43** |

另：修完无 region 缺陷后，逐 target 计数**未变**（仍 745 / 25 target），因为改动的是三个系统的
早退分支，没有新增或删除测试；`just test-fault-injection` 由 FAIL 转为 **PASS**，这才是这次修复的
可观察证据。

另：`just test-population` 在最终树上 **exit 0 / 28.1 s**，四臂全部 `provenance: measured hash is BIT-IDENTICAL to the recorded hash`（`trade_off 706/18/312`、`trade_on 759/18/259`、`movement_on 725/47/322`、`world_live 859/6/147`），11 条门禁测试 8+3 全绿。军事层不在 census 的注册表里（那份注册表是 15 核心 + movement/trade，不含 28..32），所以人口基线与本 job 无关，这是它逐位不变的原因。

---

## 5. 变异（7/7 KILLED）

驱动器 `jobs/JOB-0042-military-layer/_mutations/`（原文 transcript）与运行时脚本 `D:\WorldCreation\.tmp\mil-mutations.py`：先验证基线绿才允许变异，每轮只改一处，跑 `--lib --test military --test politics`（`--test-threads=1`），`finally` 无条件从 pristine 恢复并按 SHA-256 逐文件核对（`final restore byte-identical: True`），最后跑一次 `post-restore` 确认树仍绿（`post-restore SURVIVED exit 0`）。

| # | 变异 | 结果 | 原始失败文本（节选） |
|---|---|---|---|
| M1 | **relaxation 型**：`next = earned`（直接跳到应得军衔） | KILLED | `assertion left == right failed: the first rung of AEAAAAAAAAAAAAAAAAAAAAAAAF is the lowest rung, got [2, 3, 4]` |
| M2 | `casualties_for` 的 `if members == 0` → `if members >= 0`（永不减员） | KILLED | `assertion left == right failed: ten members field one and one of them dies`；另 `a_battle_kills_a_fraction_of_a_tenth_of_the_loser`、`a_house_that_cannot_field_an_army_makes_peace` 同红 |
| M3 | `attacker_holds` 的 `>` → `>=`（平手判给攻方） | KILLED | `systems::war_system::tests::an_even_field_is_held_by_the_defender ... panicked at crates\world-sim\src\systems\war_system.rs:447` |
| M4 | `exhausted = false`（停战不看能否出兵） | KILLED | `a_house_that_cannot_field_an_army_makes_peace ... panicked at crates\world-sim\tests\military.rs:390` |
| M5 | `WarIntensity::of` 的两个阈值对调（80/140） | KILLED | `military::war::tests::the_intensity_grades_are_the_old_thresholds ... crates\world-sim\src\military\war.rs:694` |
| M6 | `if false && !being.alive`（死者也受勋） | KILLED | `merit_is_the_only_way_up_and_a_promotion_walks_one_rung ... crates\world-sim\tests\military.rs:486` |
| M7 | `if false && ledger.is_at_war(..)`（每天重复宣战） | KILLED | `a hostile pair declares exactly one war, got [War{day:0}, War{day:1}, …, War{day:19}]`（20 条战争事实） |

### 5.1 第一轮只有 1/7 是真红，我改了代码与测试而不是改断言

第一轮（`11:56`）结果：M1 SURVIVED、M3 SURVIVED、M6 SURVIVED、M7 SURVIVED、M4/M5 锚点 MISS、只有 M2 KILLED。逐条处理：

- **M1 暴露的是一条真缺陷**：原实现 `next = next_rank(current.max(LOWEST_RUNG)).unwrap_or(earned).min(earned)`。对**从未受勋**的 being（`current == 0`），`current.max(1) = 1`，`next_rank(1) = Some(2)` → 首阶直接是 **2**。旧断言只查「相邻两条记录 +1」，所以既没看见「首阶是 2」也没看见「跳阶」。我把它改成显式入场规则：
  ```rust
  let next = if current < rank::LOWEST_RUNG {
      rank::LOWEST_RUNG
  } else {
      rank::next_rank(current).unwrap_or(earned).min(earned)
  };
  ```
  并把断言加强为「首条必须是 rung 1 + 序列连续」——加强后 M1 立刻红，且加强后的断言对**修好前的代码**也是红的（修 bug 与补测试是同一处证据链）。
- **M3 无法被集成测试杀死**，因为「平手」在运行世界里无法按需构造（双方 `with_battle_roll` 各带随机）。我因此抽出 `pub fn attacker_holds(first, second) -> bool { first > second }` 并单独钉住它的三种情形——变异这时才可被一个**确定性的**单测杀死。这是把「无法复现的巧合」翻译成「可断言的纯函数」的标准做法。
- **M6 幸存的原因**：死者留在 `beings` map 里（`alive=false` 但存在），所以 `if !being.alive { continue }` 只在有死者时才有效；而原来的 1 天测试里没有任何 being 死。我把测试拉到 20 天并加断言「任何人不得在其死亡日之后受勋」（`death_days` 从 `being.died` 事实的 **subject** 与 payload 的 tick 解码）。
- **M7 幸存的原因**：原测试只跑 1 天，重复宣战没有第二次机会发生。拉到 20 天后，重复宣战立刻显形（`War{day:0} … War{day:19}` 共 20 条）。
- **M4/M5 是锚点问题**：`cargo fmt` 改变了折行形态（M4 的 `exhausted` 已被折成两行、M5 缩进不同）。改锚点后两条都红。

---

## 5.2 整仓门禁抓到的第三个真缺陷：无 region 的世界动不了

`just test-fault-injection` **第一轮三个窗口全红**（`result=FAIL windows=0/3`），而 `cargo test -p world-sim`
是绿的。fault-harness 的 writer 日志给出了根因：

```
harness| t_ms=168 harness=error reason="advance iteration 1: the tick failed:
    system 30 produced an invalid change: a political fact needs a world region to hang on"
failed_check=the writer exited on its own (exit code 1) before the kill; the window was not hit
```

`dynasty_system` 的 `subject(state)` 把「世界没有 region」当成 `SystemError::InvalidChange`。但
`tests/fault-injection/harness/src/main.rs:242` 的 `build_world` 用的是 `WorldState::default()` +
一个填充名——**没有 region**。于是任何 `WorldState::default()` 派生的世界**第 1 tick 就死**，
而 745 条 `world-sim` 测试全部构造带 region 的 fixture，所以一条都没红。

`world_sim::default_registry()` 是产品入口（`worldctl` 与 `tests/performance` 都调它），这意味着
「不带 region 的世界」在生产路径上根本 tick 不了——只是没有人在那条路径上跑过。

**修法**（`D:\WorldCreation\.tmpix-regionless-worlds.py`）：把三个系统（`dynasty_system` 30、
`diplomacy_system` 29、`war_system` 31）的 subject 查找从 `Result` 降为 `Option`，并在 `run` 开头
`let Some(world) = subject(cx.state) else { return Ok(()) };`。理由与「没有日历就没有按年规则」
完全同构：**没有 region 的世界没有朝廷、没有派系、没有战争，对这三个系统是惰性的，不是坏的**。
`bureaucracy_system` 早已是 `let Some(subject) = … else { return Ok(()) }`，与这条规则一致。

`dynasty_system::write_phase` 因此多了一个参数，触发 clippy `too_many_arguments (8/7)`；我把四个
决策输入打包成 `struct PhaseFacts<'a> { factions, day, treasury, subject, kinds }` 而不是加 `#[allow]`。

修后 `just test-fault-injection` **`result=PASS windows=3/3 repeats=1`**（window-1 `checks=17`、
`index saves=3 generations=[3,2,1]`），`cargo test -p world-sim --all-targets` 仍 **745 passed**，
整仓 `cargo test --workspace --all-targets` **2943 passed / 166 target**，7 条变异重跑仍 **7/7 KILLED**。

**教训（本批次最重要的一条）**：`cargo test -p <crate>` 全绿不构成「这个系统能动」。能证明它的是
**产品入口**（`worldctl`）与**整仓门禁**（fault-injection / population / e2e）。745 条测试能给出
「每个函数都对」，给不出「这个组件在真实世界里跑得起来」——后者只有把系统放进 `default_registry()`
并在真实入口上跑一次才知道。

---

## 6. 偏差（与契约/旧引擎的差异，逐条说明理由）

1. **`WarIntensity::casualty_scale_bp` 用 6_000 / 10_000 / 15_000**，而旧引擎是 `0.6 / 1.0 / 1.5` 的浮点。整数化是为了确定性；归一化到 `BP_SCALE = 10_000`。
2. **`is_cataclysmic` 的判据改成 `loser*2 < winner`**。旧引擎的实现把损失加回分母，导致「惨胜」永不触发（旧代码注释已记这条缺陷）；这里没有士兵计数，只能用双方掷出的战力比。
3. **`min` 值约束**：`casualties_for` 至少 1（除非 0 人上场）。旧引擎是 10%–20% 的随机百分比；这里改成「上场人数的十分之一 × 烈度 × 份额」，且上限 8。理由：事实层里每一条 `being.died` 都要落一个具名 being，不能一天死几百人。
4. **军衔从 `LOWEST_RUNG` 入场**（见 §5.1 的真缺陷）。旧引擎 `grantRank(beingId, rank, troopType)` 是上帝视角强制授予，与新规则不同——这是**语义替换**，不是移植。
5. **丢弃 `TroopType` / `COUNTER_BONUS` / `controlledByFaction` / `loc.population` 战损**（见 §1.3），理由都是「新 `WorldState` 里没有承载它们的字段，加字段就是升版」。
6. **`war_system` 的 `writes` 含 `Society`**。这是唯一写两个 lens 的新系统；它让 `parallel_conflicts` 从 288 涨到 352（+64 条）。我保留这个诚实声明而不是缩成 `[Narrative]` 让冲突数好看——死人是世界状态，不写 `Society` 就是撒谎。

---

## 7. 未验证

1. **没有产品读写路径**：`app-api` 不认识军事事实，宿主没有 IPC，Studio 没有面板。这一层目前只能经 `worldctl`/测试看见。
2. **没有 UI**：CAP-068 的「战争地图、军衔面板、围攻动画」全部没有。
3. **军备只读科技等级**：`equipment_level = civilization.discovered.len()` 夹到 5，没有独立的「军备投资/铸炮/造船」路径，也没有旧引擎的 ±20% 装备修正以外的维度。
4. **`TERRITORY_CHANGE_PROB=0.3` 的领地易主没有实现**（`Location` 无 owner 字段）。
5. **旧引擎等价性未验证**：没有跑对照实验证明「同一场景下新规则产生与旧引擎同量级的结果」，只做了单元级阈值对齐。
6. **单 seed、单 archetype**：没有跨 seed 扫描，也不知道战争在 `realistic_earth` 之外的气候/人口结构下是否还成立。
7. **没有 fuzz / 长时间稳定性**：`WarLedger` 的三个上限（64/512/128）只在单测里被构造触发，没在长跑里验证不爆。
8. **只跑 Windows**：`worldctl` 与全部测试只在 Windows x64 上跑过。
9. **`Narrative::events` 没有裁剪机制**：军事层的 `battle` 事实是流量类（512 上限只在 fold 后的 ledger 里裁，日志本身仍无限增长）。这条风险与本批次所有事实层 job 相同。

---

## 8. 教训（写给下一个动 `world-sim` 的人）

1. **`ALL_META` 必须按 `(stage, id)` 排序，而 `default_registry` 的顺序不承载语义**。我把两个新系统插在 sports 与 bureaucracy 之间，报 `ALL_META is out of order or stale: left: id 31 … right: id 28`；正确位置是 `dynasty_system::META`（id 30）之后、`calendar_system::META` 之前（后者 stage 是 Calendar 但 id 是 1，所以它排在所有 `ResolveDomains` 之后）。
2. **`KindId::new` 本身就返回 `Result`**。`resolve(KindId::new(EVENT_KIND_BEING_DIED))?` 里如果漏了内层 `?`，报 `expected KindId, found Result<KindId, SystemError>`。
3. **`SystemId::new` 收 `u16`**，不是 `u32`。
4. **const fn 里不能用 `u32::from` / `u8::try_from(...).unwrap_or(...)`**（`E0658: cannot call conditionally-const associated function`、`` `From`/`TryFrom` is not yet stable as a const trait ``）——用 `as` 转换。
5. **「有界」必须由构造出边界状态的测试钉住**。第一轮 M1/M3/M6/M7 全部幸存，根因都是测试的**场景宽度不够**（1 天 / 只有 happy path），而不是断言写得不好。
6. **变异驱动器每轮必须从 pristine 恢复**，且锚点必须在 `cargo fmt` 之后重新读——`fmt` 会改折行，锚点会静默 MISS。
7. **`git status` 里出现 sha256 命名的文件是备份残留**，必须核对「文件自身哈希 == 文件名」再删（这次有 7 个，全部是 `cargo`/脚本留下的同内容副本，删前逐一比对过源文件）。

---

## 9. 结论

CAP-068 判 **partial**。纯逻辑侧（宣战/交战/停战/围攻/军衔/伤亡）已交付且 **7/7 变异全红**，但「战争在地图上发生、玩家能看见、能影响世界状态」这一整条产品链没有。不得据本文件把 CAP-068 判为 `complete`；施工本身已完成。
