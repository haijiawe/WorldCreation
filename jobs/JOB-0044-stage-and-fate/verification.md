# JOB-0044 — 舞台层（CAP-024）验收记录

> 判定：**partial**。CAP-024 原本横跨「舞台氛围、心境染色、困境选项、命运锚点」四件事，
> 本批只交付了**事实侧与纯逻辑侧**：氛围与心境落成 `stage.ambiance` 事实，命运锚点有了生产者
> （`FateSystem` 终于往 `Narrative.anchors` 里写），困境有了动作语法与裁决算术后端。
> 没有界面、没有投影、没有接入 `world-ai`、没有旧引擎逐字节等价性验证（见 §7 与 §9）。
> **不得**据本文件把 CAP-024 判为 `complete`——施工本身已完成，能力仍是「部分」。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`ac1192e`**「Land JOB-0044: the stage layer writes facts, not fields」 |
| 前一个绿点 | `5317730`（JOB-0043 收口，26 target / 827 passed / lib 589） |
| 起始 HEAD | `5317730` |
| 变更规模 | ****29 files changed, 11,436 insertions(+), 16 deletions(-)**（4 个新源文件 + 1 个新测试 + 注册表三处 + 四份 docs/README + 两个 job 文档 + 12 份变异证据）** |
| 验收提交时整仓 | 见下一节（本记录只绑定该提交这一刻的 `world-sim` 数字） |
| 判定 | **partial**（CAP-024；施工本身已完成，能力仍是「部分」） |

绑定表已在本提交内回填；`git show <落地提交> -- jobs/JOB-0044-stage-and-fate` 可核对同一份文件。

## 1. 交付了什么

### 1.1 新增模块（`crates/world-sim/src/stage/`）

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---:|---:|---:|---|
| `mod.rs` | 7,691 | 161 | 3 | `BP_SCALE`/`DEFAULT_TICKS_PER_DAY`/`AMBIANCE_WINDOW_DAYS`/`ANCHOR_WINDOW_DAYS`、字节助手 `id_at`/`word4`/`half`（转 `crate::politics` 的 `pub(crate)` 版本，并**加前置越界检查**）、`event_matches`、`kind_of` |
| `ambiance.rs` | 34,957 | 875 | 13 | `AmbianceKind` 3 档、`AmbianceReason` 8 档、`AmbianceFact`（12 B）、`AmbianceLedger`、`StageSystem`（id 35） |
| `dilemma.rs` | 31,885 | 776 | 12 | `DilemmaAction` 10 档 + 事实桥接、`DilemmaRisk` 3 档 + `RiskProfile`、`sanitize_label`、`adjudicate`、`resolve_effect` |
| `anchor.rs` | 36,098 | 895 | 10 | `AnchorCause` 5 档、`AnchorRecord`（30 B）、`AnchorFact`（21 B）、`AnchorLedger`、`FateSystem`（id 36） |

`stage` 模块共 **38 条单测**（`ambiance` 13 / `anchor` 10 / `dilemma` 12 / `mod` 3），全部在 lib target 内。

### 1.2 新增系统（`crates/world-sim/src/systems/mod.rs` 接线，实现在 `stage/` 内）

| id | 系统 | stage | cadence | reads | writes | `parallel_safe` |
|---:|---|---|---|---|---|---|
| 35 | `StageSystem` | `ResolveDomains` | `EVERY_TICK` | `Society, Physical, Narrative` | `Narrative` | `false` |
| 36 | `FateSystem` | `ResolveDomains` | `EVERY_TICK` | `Society, Physical, Narrative` | `Narrative` | `false` |

两个系统都**只写 `Narrative`**。氛围、心境、锚点都是推导出来的，一个状态字段都没加。

### 1.3 内核写入路径新增一个 mutation

`crates/world-sim/src/change.rs:294` 新增变体 **24** `Mutation::TakeAnchor { being, anchor, tick }`，
六张 match 表全部改齐（`kind()` `:418` → `"TakeAnchor"`、`aggregate_kind()` `:434` → `"being"`、
`subject()` `:469`、`field()` `:515` → `"anchor"`、`ordinal()` `:549` → `24`、`after_text()` `:637`）。
`crates/world-sim/src/applier.rs` 新增两臂：`validate`（`:544`）与 `land`（`:837`），
外加 `pub const ANCHOR_WINDOW_TICKS: u64 = 4 * 400 * 24;`（`:27`，400 = `climate.rs` 能产出的最长年）。

**这是 `Narrative.anchors` 的第一个写入者**。该字段是 JOB-0009 加进 `SchemaVersion` 5 的，
文档当时明写「目前没有任何 mutation 会往里写，命运引擎将拥有那个写」——本批兑现了这句话，
**没有改布局，所以两条金样都没有重生成**。

### 1.4 集成测试（`crates/world-sim/tests/stage.rs`，21,595 B / 526 行 / 10 test）

| 测试 | 钉住什么 |
|---|---|
| `a_mood_is_filed_once_a_day_from_yesterdays_news` | 心情一天一条、只描述昨天、reason/kind 正确 |
| `the_worst_news_of_the_day_wins_the_stage` | 同日节庆 + 战争 → 只落 1 条且是 `Stern` |
| `a_heavenfall_is_stern_and_a_seasonal_storm_is_oppressive` | `nature.disaster.start` 改判肃杀、`nature.weather.extreme` 仍压抑 |
| `a_mood_returns_the_stage_to_its_base` | `expire_day` 到期后 `active()` 归 `None` |
| `an_anchor_is_filed_for_the_next_decision` | 锚点写进**下一个**决策 tick，不是文件 tick |
| `a_landed_anchor_overrides_the_decision` | 锚点压过饥饿本能；死者不能领锚（`NotAlive`）；不能写进已决策的 tick（`anchor_tick`） |
| `a_year_files_no_more_anchors_than_the_cap` | 200 候选 → 恰好 8 条，同一 being 不重复 |
| `a_grace_runs_out_exactly_once` | 过期事实恰好 1 条、载荷 21 B、之后不再重复 |
| `an_anchor_resolves_when_its_cause_reaches_its_subject` | 因果到达才兑现；早于 `due_day` 不得兑现；他人因果不算 |
| `the_payloads_are_the_frozen_lengths` | `AMBIANCE_LEN == 12`、`ANCHOR_OUTCOME_LEN == 21`、`ANCHOR_GRACE_YEARS == 3` |

### 1.5 八种新事实 kind 与定长载荷

| kind | 载荷字节 | 结构 |
|---|---:|---|
| `stage.ambiance` | **12** | `kind(1) + weight_bp(2) + day(4) + expire_day(4) + reason(1)` |
| `fate.anchor_due` | **30** | `subject(16) + kind(1) + cause(1) + day(4) + due_day(4) + grace_day(4)` |
| `fate.anchor_resolved` | **21** | `subject(16) + kind(1) + day(4)` |
| `fate.anchor_missed` | **21** | 同上 |

困境层本批**不新增事实 kind**：选项一经裁决，落的是**既有**的七条动作事实
（`diplomacy.treaty`、`trade.clearing`、`hero.awewakened`、`culture.work`、`military.rank`、
`being.contact`、`diplomacy.marriage`），`conceal`/`submit`/`flee` 故意没有对应事实——
它们的后果是延期的，走 `latent_hazard_bp`。

## 2. 为什么是事实而不是字段

| 若写成字段 | 代价 |
|---|---|
| `WorldState` 加 `ambiance: Option<Ambiance>` | 升 `SchemaVersion` 5→6 → 44 kernel-vectors + 234 world-golden + 人口四臂基线全部重生成，且「同 seed 两跑相等」的证明链要重走一遍 |
| `WorldState` 加 `mood: BTreeMap<EntityId, Mood>` | 同上，而且心境是**每日重算**的派生值，落地就等于允许它以不一致的状态被快照下来 |
| 困境选项进状态 | 选项内容是 LLM 产的散文，进状态就破坏 D-NARR-1（散文永不进 `WorldState`） |

事实化的代价是本文件 §5 的变异必须逐条钉住「推导规则」而不是「字段读写」——这正是本批做的工作。

## 3. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **27 target / 837 passed / 0 failed / 0 ignored**（基线 26 target / 827；lib **589**，`tests/stage.rs` **10**） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | **0** |
| `cargo fmt -p world-sim -- --check` | **0** |
| `cargo run -q -p kernel-vectors -- --check` | `kernel-vectors: OK ... (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `ok: ... matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo test -p worldctl --test golden` | **4 passed** |

两条金样都**没有重生成**：本批没有改任何被金样覆盖的语义。

### 3.1 27 个 target 是怎么加起来的

`--all-targets` 覆盖 lib + 27 个集成测试二进制。逐 target 求和 837：

- lib **589**（含 `stage` 38 条）
- `tests/stage.rs` **10**（新增）
- 其余 25 个 target 与基线 **827 减去 lib 551 与各旧 target** 的差额逐位可对，没有旧测试被删。

## 4. 行为证据

### 4.1 心情是一天一条，且只描述昨天

`ambiance.rs` 的 `StageSystem::run` 先过 `!is_first_tick_of_day` 早退，再看 `floor = now - ticks_per_day`
的事件窗口——**当天的事件还在陆续到来，先下结论就是在猜**。变异 M6 把 `floor` 改成 `now` 后，
`a_war_yesterday_colours_the_stage_today_once_and_only_once` 立刻报 `one filing a day, not one a tick`。

### 4.2 最坏的新闻胜出，且天示与天气不同色

`nature.disaster.start`（天示）落 `Stern`，`nature.weather.extreme`（时令之苦）落 `Oppressive`，
这是把旧引擎 `HEAVENFALL_DISASTER_TYPES = {"meteor","volcano"}` 的改判语义搬过来的。
平手时按 `AmbianceKind::code` 升序取第一个，即坏消息优先。

### 4.3 锚点必须为「还能影响的决策」而写

这是本批最重要的一个真缺陷。`FateSystem` 与 `StageSystem` 都在 `ResolveDomains`(5) 跑，
而认知在 `DecideLocal`(3) 跑。**先把锚点写进 `now` 的 tick，等于写进一个当 tick 已经没人再读的槽位。**
修法：`Mutation::TakeAnchor { tick: now.next() }`。

变异 M2（`tick: now`）被 `an_anchor_is_filed_for_the_next_decision` 抓住，断言是「锚点所在的 tick 必须晚于 due 事实的 tick」。

### 4.4 年度上限需要日闸门才成立

同一个缺陷的另一半：`day_of_year == 0` 覆盖一整天的 **24 个 tick**，上限 `MAX_ANCHORS_PER_YEAR = 8`
是每 tick 检查的，所以只查 `day_of_year` 会让一年发出最多 8×24 个锚。实测 20 人世界发出 20 个。
修法是把 `is_first_tick_of_day` 也加进闸门。变异 M1（去掉日闸门）后，200 候选的世界发出 **185** 个锚。

### 4.5 锚点事实挂 being 自己，不是挂世界

`fate.anchor_due` 的 subject 最初用的是 `world_subject(state)`（= 第一个 region），
debug 单跑看到 20-being 世界 tick 0 落的 5 条 due 事实全部挂 `region(1)`。
它的 subject 必须是**被选中的那个 being**，否则「这个锚点属于谁」这条信息根本没写进事实里。
变异 M4 把 subject 改回 region，被 `an_anchor_is_filed_for_the_next_decision` 抓住。

### 4.6 未到期不得兑现

`record.fires_on(day)` 才允许 `fate.anchor_resolved`。只查 `resolved || missed` 会让「恰好早到的因果」
把三年后的事提前兑现——变异 M3 被 `an_anchor_resolves_when_its_cause_reaches_its_subject` 抓住，
断言用一条 `due_day: 40` 的记录配合第 1 天的战斗。

### 4.7 宽限只到期一次

`AnchorRecord::lapsed_on` 原本是 `!self.resolved && !self.missed && is_expired(...)`，
但 `miss()` 会在折叠后重新读回 `missed = false` 的记录——过期事实于是每 tick 重复落一条。
变异 M8（去掉 `!self.missed`）被 `the_ledger_resolves_and_expires_without_duplicating` 抓住。

### 4.8 死者的锚进不来、已决策的 tick 进不来

`Mutation::TakeAnchor` 的 `validate` 必须同时走 `require_being_alive` 与 `anchor_tick < ctx.tick` 两条拒绝。
变异 M5（去掉 `require_being_alive`）被 `a_landed_anchor_overrides_the_decision` 抓住，
断言精确到 `Err(ApplyError::NotAlive { .. })` 与 `Err(ApplyError::ValueOutOfRange { field: "anchor_tick", .. })` 两个变体。

### 4.9 数字承诺要么整块消失，要么整条选项消失

`sanitize_label` 只丢「整体就是一个量」的 token（`+20`、`3`、`七天`），**词中间的承诺不删**
——切掉词中间的数字等于写出没人写过的标签。残留在词里的承诺由 `option_problem` 的
`carries_a_number` 整条拒绝。变异 M7（关掉 `carries_a_number` 检查）被
`an_option_with_an_unstrippable_number_is_refused` 抓住。

## 5. 变异

驱动器 `_mutations/driver.py`（主理人亲手写，`finally` 无条件还原 + 逐文件 SHA-256 核对）。
pristine 前缀：`anchor=4d84acaca8b72b6a`、`ambiance=6dfb060da05d26fc`、`dilemma=58c1d83e248de260`、
`applier=088700f2cc6d0c17`、`tests=0a13168ff2aff7bb`。

| # | 变异 | 类型 | 结果 | 抓捕者 |
|---:|---|---|---|---|
| M1 | 年选锚丢掉日闸门 | relaxation | **KILLED** | `a_year_files_no_more_anchors_than_the_cap`（`two hundred candidates filed 185 anchors; the cap is 8`） |
| M2 | 锚点写进文件它的 tick | 语义 | **KILLED** | `an_anchor_is_filed_for_the_next_decision` |
| M3 | 锚点未到期就兑现 | 语义 | **KILLED** | `an_anchor_resolves_when_its_cause_reaches_its_subject` |
| M4 | 锚点事实挂世界而非 being | 语义 | **KILLED** | `an_anchor_is_filed_for_the_next_decision` |
| M5 | 落地锚点丢掉存活检查 | relaxation | **KILLED** | `a_landed_anchor_overrides_the_decision`（`matches!(apply(...), Err(ApplyError::NotAlive {..}))`） |
| M6 | 心情从今天的新闻里出 | 语义 | **KILLED** | `stage::ambiance::tests::a_war_yesterday_colours_the_stage_today_once_and_only_once`（`one filing a day, not one a tick`） |
| M7 | 标签里的数字承诺被接受 | relaxation | **KILLED** | `stage::dilemma::tests::an_option_with_an_unstrippable_number_is_refused` |
| M8 | 过期锚点每 tick 重落 | 语义 | **KILLED** | `stage::anchor::tests::the_ledger_resolves_and_expires_without_duplicating` |
| M9 | 年度上限被忽略 | relaxation | **KILLED** | `a_year_files_no_more_anchors_than_the_cap`（200 候选无上限发 **47** 个） |

**9/9 KILLED、0 SURVIVED、0 BUILD ERROR**。五个文件 `final restore byte-identical: True`，
`post-restore exit 0: True`。证据在 `_mutations/`（11 份，含 `baseline.txt` 与 `post-restore.txt`）。

### 5.1 第一轮只有 6/9，三条存活的都靠补测试才杀掉

第一轮跑出 `KILLED=6 SURVIVED=3`，存活的是 M3、M5、M9。三条的处理方式**都不是改断言**：

- **M3（未到期兑现）**：原测试的 due 记录 `due_day == day`，所以「查不查 `fires_on`」看不出差别。
  补一条 `due_day: 40` 的 `not_yet` 记录，配合第 1 天的战斗事件——**只有让因果早到，规则才可观测**。
- **M5（放行死者的锚）**：原测试只测活人领锚成功，`require_being_alive` 删掉也不影响。
  补两个拒绝用例：死体领锚 → `NotAlive`；写进已决策的 tick → `ValueOutOfRange { field: "anchor_tick" }`。
- **M9（无视年度上限）**：原测试用 20 个 being、断言 `due.len() <= 8`。20 候选 × 25% 概率，
  **期望约 5 个**，没有上限也常常正好 ≤ 8。改成 **200 人**后，无上限会发约 50 个
  （实测 47），断言 `due.len() == MAX_ANCHORS_PER_YEAR` 才有意义。

### 5.2 三条教训

1. **「有界」类断言必须先让边界可被触碰**。`due.len() <= 8` 在 20 个候选上是一条永远为真的断言；
   它与「测了这个上限」毫无关系。
2. **去重规则的测试必须能造出「第二个主体」或「第二个时刻」**。M3 与 M8 都栽在这一点上：
   单一时刻的测试无法区分「规则生效」与「规则不存在」。
3. **驱动器每轮必须从 pristine 原文恢复再施加真变异**。第一轮两个脚本锚点写错
   （ambiance 的 `let floor` 前有 8 个空格、dilemma 的 `carries_a_number(&label)` 不叫 `&sanitized`），
   报 `MISS` 而不是 `SURVIVED`——但如果沿用前一轮泄漏的变异，会把别人的账记到这一轮头上。

## 6. 与前序 job 的关系

- **JOB-0009**（心智与叙事）加了 `Narrative.minds` 与 `Narrative.anchors`（`SchemaVersion` 5）。
  `SetMindGoal` 是 `minds` 的写入者；本批补上了 `anchors` 的写入者 `TakeAnchor`。
  两个字段现在都有生产者，也都仍然只被一个系统写。
- **JOB-0041**（政治层）确立了「世界级事实必须挂最低 region」与「无 region 时惰性 `return Ok(())`」。
  本批继承惰性规则，但**锚点事实例外地挂 being**——因为锚点的语义就是「属于这个人的转折」，
  挂 region 等于把它变成世界事件。
- **JOB-0042**（军事层）的 `military.war`/`military.battle`/`underworld.gang_hit` 是本批氛围与锚点的主要输入。
  `classify_anchor` 与 `reason_for_kind` 只认**本仓真的会发出的** kind，两个分类器都有测试钉住这一点。
- **JOB-0043**（探索层）的 `culture.reference`（对世界变化的指认）映射到 `AnchorCause::Turning`。

## 7. 偏差（recorded deviations）

1. **旧引擎的「每季/每月」节奏改成本地日**。旧 `StageDirectorEngine` 订阅事件总线即时反应；
   新内核只有 tick 与日，本批统一到「每个本地日的第一个 tick」。这是**语义变化**，不是参数搬运。
2. **`AMBIANCE_PROFILES` 的三档数值原样保留**（`肃杀 0.9/6`、`压抑 0.8/5`、`欢腾 0.7/3`），
   但皮肤名（`猩红`/`幽蓝`/`暖金`）不进内核——颜色是 UI 的事，`lighting()` 只在测试里用。
3. **`scaleOf` 的下限 0.6 保留为 `AMBIANCE_MIN_SCALE_BP = 6_000`**。旧引擎的理由是「小摩擦不静默消失」，
   新内核保留同一把尺（强度与时长共用）。
4. **困境的 10 个动作全部移植，但事实桥接换了 7 个 kind**。旧引擎桥接的是它自己的事件名；
   新内核桥接到本仓真实存在的 `diplomacy.treaty` 等。`conceal`/`submit`/`flee` 仍然没有事实——
   这条是有意的（延期隐患）。
5. **`RISK_PROFILES` 的三个数原样保留**（`safe {0.3, 0.05, +0.05}`、`bold {0.6, 0.25, -0.05}`、
   `reckless {0.9, 0.55, -0.2}`），但 `mood_milli` 用千分位整数而不是浮点，避免内核里出现 f64。
6. **`fateAnchorService` 的「跨年结算一次」改成「日边界结算 + 到期日判据」**。旧引擎一年只跑一次，
   所以宽限期最短单位是年；新内核每 tick 都在看，但 `fires_on`/`lapsed_on` 把有效窗口仍然是年。
7. **`ANCHOR_PROBABILITY_BP = 2_500` 是 25%**。旧引擎的 `effectiveAnchorProbability` 是每年掷一次；
   新内核保留「宽限越少概率越高」的阶梯，封顶 `BP_SCALE`。
8. **没有实现旧引擎的「LLM 出选项、引擎裁决」整条链路**。本批只做了语法与算术（`adjudicate`/`resolve_effect`），
   接 `world-ai` 是后续 job 的事。

## 8. 未验证的东西

1. **没有投影、没有 `app-api`、没有 UI**。氛围、心境、困境在本批里没有消费者，只有测试在读。
2. **没有接入 `world-ai`**。困境选项的生成、散文叙事都还不在链路上。
3. **没有旧引擎的逐字节等价性验证**。§7 的七条偏差是**阅读**得出的，不是跑对比得出的。
4. **单 seed**。所有集成测试用固定构造的世界；没有 fuzz、没有长跑、没有多 seed 统计。
5. **Windows only**。本批的门禁全部在 Windows 上跑；无 WSL、无 docker，跨平台确定性仍未取证。
6. **`Narrative::events` 仍无裁剪机制**，而本批又加了 4 种 kind（`stage.ambiance` + 3 个 `fate.*`），
   并且 `FateSystem` 每 tick 都可能往事件日志里塞过期事实。**长跑世界的事件日志会无界增长**，
   这是本批加剧的已知风险。
7. **`ANCHOR_WINDOW_TICKS = 4 * 400 * 24` 是按「Grace(3 年) + 1 年余量 × 最长年 400 天」定的**，
   没有测试钉住「400 是 `climate.rs` 的上限」这件事本身（它写在注释里）。

## 9. 结论

JOB-0044 的**施工**已完成：两套系统（35/36）落地、`Narrative.anchors` 有了生产者、
困境的语法与算术后端成型、9/9 变异全红、六条门禁全绿、两条金样未重生成。

但 CAP-024 的能力判定仍是 **partial**：没有界面、没有投影、没有 AI 接入、没有旧引擎等价性、
无跨平台取证。据本文件把 CAP-024 判为 `complete` 是错的。
