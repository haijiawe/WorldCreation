# JOB-0045 — 工业层（CAP-046）验收记录

> 判定：**partial**。CAP-046 原本横跨「蒸汽机械发明、工坊生产、动力装置升级、齿轮科技扩散」四件事，
> 本批只交付了**事实侧与纯逻辑侧**：工坊、发明、动力阶梯都成了可从事件日志折叠出来的记录，
> 两道闸门（科技门槛、资源约束）都接在既有的内核数据上。没有界面、没有投影、没有接入
> `world-ai`、发明**不改变任何产量**、没有旧引擎等价性验证（见 §7 与 §9）。
> **不得**据本文件把 CAP-046 判为 `complete`——施工本身已完成，能力仍是「部分」。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`33de63d`**「Land JOB-0045: the industry layer writes facts, not fields」 |
| 前一个绿点 | `cadbd2f`（JOB-0044 收口，27 target / 837 passed / lib 589） |
| 起始 HEAD | `cadbd2f` |
| 变更规模 | ****28 files changed, 10,749 insertions(+), 14 deletions(-)**（5 个新源文件 + 1 个新测试 + 注册表两处 + 四份 docs/README + 两个 job 文档 + 13 份变异证据）** |
| 验收提交时整仓 | 见 §3（本记录只绑定该提交这一刻的 `world-sim` 数字） |
| 判定 | **partial**（CAP-046；施工本身已完成，能力仍是「部分」） |

绑定表已在本提交内回填；`git show <落地提交> -- jobs/JOB-0045-industry` 可核对同一份文件。

## 1. 交付了什么

### 1.1 新增模块（`crates/world-sim/src/industry/`）

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---:|---:|---:|---|
| `mod.rs` | 10,052 | 199 | 3 | 旧引擎的九个常量、`workshop_id`/`invention_id` 纯函数、三条带边界检查的载荷读取器（`half_at`/`word4_at`/`word_at` 返回 `Option`） |
| `power.rs` | 13,022 | 340 | 5 | `PowerLevel` 1..=5 闭集、`PowerRung`（5 B）、`PowerLedger`（只许往上爬）、`level_of` |
| `workshop.rs` | 25,810 | 711 | 7 | `WorkshopScale` 1..=5、`Specialty` 5 闭集、建坊（46 B）与扩建（29 B）事实、`WorkshopLedger`、**`has_materials` 资源闸门** |
| `invention.rs` | 16,910 | 418 | 5 | `InventionType` 5 闭集、发明（32 B，效率用基点）、`InventionLedger` + 上限 50 |

合计 **20 条单测**（`mod` 3 / `power` 5 / `workshop` 7 / `invention` 5）。

### 1.2 新增系统

| id | 系统 | stage | cadence | reads | writes | `parallel_safe` |
|---:|---|---|---|---|---|---|
| 37 | `IndustrySystem` | `ResolveDomains` | `EVERY_TICK` | `Physical, Society, Civilization, Economy, Narrative` | **`Narrative`** | `false` |

实现在 `crates/world-sim/src/systems/industry_system.rs`（17,680 B / 441 行 / 3 单测）。

**本批没有新增任何 `Mutation` 变体**：工坊、扩建、发明、动力四级全是 `AppendEvent`。这是本批与
JOB-0044 最直接的结构差别——那一批必须新增 `TakeAnchor` 因为 `Narrative.anchors` 是状态字段；
这一批四样东西都只是"发生在某天的事"，事件日志本来就是它们的家。

### 1.3 集成测试（`crates/world-sim/tests/industry.rs`，19,573 B / 483 行 / 10 test）

| 测试 | 钉住什么 |
|---|---|
| `a_world_that_never_found_steam_never_builds_a_workshop` | 没有 `SteamPower` 的四十个紧凑年：三种事实一条都不落 |
| `a_location_without_surplus_gets_no_workshop` | 缺粮 1 g → 建坊 0；补满粮 → 年内建坊成功 |
| `a_workshop_is_filed_under_its_location_and_never_as_a_subject` | 事实挂 location(1) 而不是 region；载荷 46 B；折叠与事实数一致 |
| `the_world_climbs_one_rung_at_a_time_and_stops_at_the_top` | 级别单调上升、载荷 5 B、折叠与事实数差 1（起始就在第一级） |
| `an_upgrade_needs_the_inventions_the_old_engine_priced_it_at` | 没有发明 → 三百年 0 次升级；付清 3 项 → 升级发生 |
| `the_yearly_budget_is_a_year_not_a_day` | 九个够格的镇子、只跑一天：建坊至多 1 座 |
| `industry_writes_nothing_but_facts` | 十二年后 `physical`/`society`/`economy`/`civilization` 逐段未变，且确实写了东西 |
| `the_payloads_are_the_frozen_lengths` | 46 / 29 / 32 / 5 |
| `a_workshop_expands_upward_and_only_once_per_year` | 二十年后扩建次数 ≤ 阶梯长度，且折叠的 scale 与事实数一致 |
| `the_ceilings_are_the_old_numbers` | 30 / 50 / 3 / 20 / 2,000 / 10,000、`SteamPower` 是第 4 级 |

### 1.4 四种新事实 kind 与定长载荷

| kind | 字节 | 结构 | subject |
|---|---:|---|---|
| `industry.workshop_founded` | **46** | `id(8) + location(16) + founder(16) + scale(1) + specialty(1) + day(4)` | location |
| `industry.workshop_expanded` | **29** | `id(8) + location(16) + scale(1) + day(4)` | location |
| `industry.invention` | **32** | `id(8) + inventor(16) + kind(1) + level(1) + efficiency_bp(2) + day(4)` | being |
| `industry.power_upgrade` | **5** | `level(1) + day(4)` | 最低 region |

## 2. 为什么是事实而不是字段

| 若写成字段 | 代价 |
|---|---|
| `WorldState` 加 `workshops: BTreeMap<EntityId, Vec<Workshop>>` | 升 `SchemaVersion` 5→6 → 44 kernel-vectors + 234 world-golden + 人口四臂基线全部重生成 |
| 加 `inventions: Vec<Invention>` | 同上；而且发明的 `efficiency` 是**没有被任何消费者读过**的装饰值，落地等于给装饰值一个权威位置 |
| 加 `power_level: u8` | 同上；动力等级是"发生过一次跃迁"的结果，落地就丢掉了**它什么时候跃迁**这个信息 |

旧引擎把这三样都放在 `engineStateStore`（`steamWorkshops` / `steamInventions` / `steamPowerLevel`），
而且**字段没在 `EngineState` 接口声明过**，代码用 `as any` 兜底。事实化的直接收益是：
「这个世界哪一年造出复合蒸汽机」现在是一个可查的事件，而不是某个 store 里的当前值。

## 3. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **28 target / 870 passed / 0 failed / 0 ignored**（基线 27 / 837；lib **612**，`tests/industry.rs` **10**） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | **0** |
| `cargo fmt -p world-sim -- --check` | **0** |
| `cargo run -q -p kernel-vectors -- --check` | `kernel-vectors: OK ... (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `ok: ... matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo test -p worldctl --test golden` | **4 passed** |

两条金样都**没有重生成**：本批没有改任何被金样覆盖的语义。

## 4. 行为证据

### 4.1 没发现蒸汽的世界永远造不出工坊

`IndustrySystem::run` 在读任何别的数据之前先查
`cx.state.civilization.discovered.contains(&TechNode::SteamPower)`。变异 M1 删掉这一句后，
`a_world_that_never_found_steam_never_builds_a_workshop` 立刻报出建坊事实。

这条测试第一版只跑一年，**跑不出结论**：建坊骰子是 50%，一年里空手是常态，所以"空日志"既可能是
闸门，也可能只是运气。改成四十个紧凑年（`FAST_YEAR = 4` tick，见 §4.6）之后，一个允许建坊的世界
在四十次 50% 机会里一次都不出手的概率是 `2^-40`，空日志才真的只指向闸门。

### 4.2 没有余粮的镇子没有工坊

`has_materials` 同时要求 `food_stock >= 20 g` 与 `population_at >= 3`。旧引擎**一道门都没有**：
`evaluateWorkshopExpansion` 与建坊分支只看骰子和上限。变异 M2 删掉粮食那一句后，
`industry::workshop::tests::a_location_without_surplus_gets_no_workshop`
在 `!has_materials(&state, at)` 处红掉。

这条测试同样是三段式的：先"人多粮少 → 不合格"，再"补粮 → 合格"，最后"粮够人死光 → 不合格"。
只有三段都在，才能说清是哪一条约束在起作用。

### 4.3 动力阶梯的价钱是旧引擎的 `powerLevel * 3`

`inventions_required_for(level) = level.code() * 3`，写成乘法而不是表，两者无法漂移。
变异 M3 删掉这句判定后，`an_upgrade_needs_the_inventions_the_old_engine_priced_it_at` 红掉。

这条测试第一版有**两个**问题，都靠真实运行暴露：

1. 只跑一天——年闸门根本没到，测的是时间不是价钱；
2. 把"没有发明"那一臂也植入了一座工坊，于是升级骰子照常掷；改成"食物低于门槛 ⇒ 没有工坊 ⇒
   没有发明 ⇒ 没有升级"的连锁之后，空日志才只可能由价钱解释（并且断言了 `founded.len() == 0`
   作为前置，避免这条臂自己骗自己）。

### 4.4 年闸门是年，不是日

`day_of_year == 0` 覆盖一整天的 24 个 tick（紧凑历下是 1 个 tick，但规则不变）。
变异 M4 只保留 `day_of_year` 检查后，`the_yearly_budget_is_a_year_not_a_day`
在九个够格镇子的世界上报出多于一座工坊。

### 4.5 工坊挂 location 而不是挂世界

`push(out, &kinds.founded, location, ...)`。变异 M5 改成 `world_subject()` 后，
`a_workshop_is_filed_under_its_location_and_never_as_a_subject` 报
`assertion left == right failed: a workshop hung off something else`。

> 这条与 JOB-0044 的 `fate.anchor_due` 是**同一种缺陷**（挂错主体），但两批的方向相反：锚点是
> 一个人的故事，必须挂 being；工坊是一件东西，不是实体，只能挂 location。判断标准是
> 「这个事实在讲谁」。

### 4.6 长跑臂用紧凑历，但没有削弱语义

`compress_calendar` 把 `day_length_ticks` 设成 1、`days_per_year` 设成 4（日历是状态的一部分）。
语义没有变：`is_first_tick_of_day` 与 `day_of_year == 0` 是与历法无关的判据，所以"一年一次"
仍然是"一年一次"，只是这一年从 8,640 tick 变成 4 tick。三千年的臂从 **40 秒降到 3.9 秒**，
而且跑的是**更多**年份（300 而不是 12）。

### 4.7 阶梯只许上行，上限真的存在

- `PowerLedger::climb` 拒收 `rung.level <= current()`。变异 M6 删掉这一句后
  `the_ledger_only_ever_climbs` 红掉。
- `current()` 取**最后一条**而不是第一条。变异 M9 改成 `.first()` 后
  `the_ledger_only_ever_climbs` 与 `the_top_rung_has_nowhere_to_go` 同时红掉。
- `InventionLedger::file` 在第 50 条之后拒收新记录。变异 M7 删掉上限后
  `the_ceiling_is_enforced_at_the_file` 红掉。
- `Invention::from_event` 对 `efficiency_bp` 越界**拒收而不 clamp**。变异 M8 改成 `clamp` 后
  `an_efficiency_outside_the_range_is_refused_rather_than_clamped` 红掉。

## 5. 变异

驱动器 `_mutations/driver.py`（主理人亲手写，`finally` 无条件还原 + 逐文件 SHA-256 核对）。
pristine 前缀：`mod=93ed1b1f17236dc0`、`power=b0ece35c4001d152`、`workshop=a1156aa4508dbf26`、
`invention=a0e4679164e37d3f`、`system=537646cb6123d6e1`、`tests=3b1621f712e9a66c`。

| # | 变异 | 类型 | 结果 | 抓捕者 |
|---:|---|---|---|---|
| M1 | 删掉科技闸门 | relaxation | **KILLED** | `a_world_that_never_found_steam_never_builds_a_workshop` |
| M2 | 删掉粮食闸门 | relaxation | **KILLED** | `industry::workshop::tests::a_location_without_surplus_gets_no_workshop` |
| M3 | 不收取升级价钱 | relaxation | **KILLED** | `an_upgrade_needs_the_inventions_the_old_engine_priced_it_at` |
| M4 | 年闸门丢掉日闸门 | relaxation | **KILLED** | `the_yearly_budget_is_a_year_not_a_day` |
| M5 | 工坊挂世界而不是挂自己的 location | 语义 | **KILLED** | `a_workshop_is_filed_under_its_location_and_never_as_a_subject` |
| M6 | 阶梯可以往下走 | 语义 | **KILLED** | `industry::power::tests::the_ledger_only_ever_climbs` |
| M7 | 发明上限被忽略 | relaxation | **KILLED** | `industry::invention::tests::the_ceiling_is_enforced_at_the_file` |
| M8 | 越界效率被 clamp 而不是拒收 | 语义 | **KILLED** | `industry::invention::tests::an_efficiency_outside_the_range_is_refused_rather_than_clamped` |
| M9 | 当前等级读第一条而不是最后一条 | 语义 | **KILLED** | `the_ledger_only_ever_climbs` + `the_top_rung_has_nowhere_to_go` |

**9/9 KILLED、0 SURVIVED、0 BUILD ERROR、0 ANCHOR MISS**。六个文件
`final restore byte-identical: True`，`post-restore exit 0: True`。
证据在 `_mutations/`（12 份，含 `baseline.txt` 与 `post-restore.txt`）。

### 5.1 第一轮 7/9，两条存活的处理方式不同

- **M1（科技闸门）**：存活原因是**测试太短**而不是断言太松。一年只掷一次 50% 的骰子，
  空日志是常态。修法是把同一臂跑四十个紧凑年，让"空"成为几乎不可能发生的事件。
- **M9（`level_of` 的零值保护）**：`if rating == 0 { return FIRST }` 这一支**是死代码**——
  `PowerLevel::from_code(0)` 本来就返回 `None`，通配臂同样落到 `FIRST`。删掉它之后
  全套测试一模一样地绿，这不是"测试不够"，而是**这个分支没有可观测行为**。
  修法是删掉分支、在文档里写明理由，并把 M9 换成一条真正有行为的变异
  （`current()` 读错端），后者立刻被杀。

### 5.2 三条教训

1. **概率型世界的"空日志"必须先证明不是运气**。M1 的第一版就是拿一次 50% 骰子的结果当证据。
2. **活着的变异不一定是测试不足，有时是代码冗余**。M9 存活暴露的是一条无行为分支，
   正确的响应是删代码而不是加断言。
3. **长跑臂要跑得起，才不会为了速度牺牲结论**。紧凑历把三千年从 40 秒压到 3.9 秒，
   于是"跑得久"和"测得准"不再是取舍。

## 6. 与前序 job 的关系

- **JOB-0044**（舞台层）确立了「年闸门必须是 `day_of_year == 0` **且** `is_first_tick_of_day`」。
  本批直接继承，并由 `the_yearly_budget_is_a_year_not_a_day` 重新证明了一遍——这条规则
  现在有两次独立取证。
- **科技梯子**（`technology_system`，id 13，JOB-0005 时代）提供 `TechNode::SteamPower` 与
  人口/接触两道门。本批**不重造**科技门槛，只读它：`discovered.contains(&TechNode::SteamPower)`。
- **JOB-0041/0042** 确立的「无 region 时惰性 `return Ok(())`」在本批同样适用
  （动力等级需要一个 region 当 subject）。
- **经济层**（`market_system` id 10、`production_system` id 8）提供 `Location::food_stock`，
  本批的资源闸门读它；但本批**不写它**——发明不改产量。

## 7. 偏差（recorded deviations）

1. **旧引擎的三个事件名一个都没用**。文件头注释承诺 `steam.invention` /
   `steam.workshop_expanded` / `steam.power_upgrade`，但**全文没有任何 `emit` 调用**，
   产出全走 `recordNarrative()`。本批用的是新名字（`industry.*`），因为照旧名字订阅
   从来没工作过。
2. **旧引擎的两个订阅源在新仓都不存在**：`being.train_milestone` 与 `construction.city_founded`
   在本仓没有对应 kind。本批改成纯年度节拍推进，不假装订阅。
3. **工匠筛选被换掉**。旧引擎扫 `role` 字符串里的 `匠/工/师/技`；本仓 `Being` 没有 role 字段，
   改成"最低标识符且尚未发明过的人"。
4. **发明名不生成**。`INVENTION_NAME_PARTS_A`/`_B` 的中文拼接不进内核（D-NARR-1）。
5. **`efficiency 20..100` 改成基点 `2_000..=10_000`**，与全仓的比例单位统一。
6. **`powerReq` 改名 `level`**，语义从"这个发明需要几级动力"变成"发明当时世界在第几级"。
   两者在旧引擎里恒等（升级门槛保证），但后者是可从事实读出的，前者要另存。
7. **`SteamWorkshop.powerLevel` 被删掉**。旧记录每个工坊带一个动力等级，而世界又有一个
   全局 `steamPowerLevel`；两个真相会漂移。本批只保留世界级 `industry.power_upgrade`。
8. **月/年的节奏**：旧引擎按 `TICK_MS = 60000` 的游戏年去重，本批按本地历的日/年边界，
   与历法绑定而不是与墙钟绑定。
9. **本批没有 `train_milestone` 那条 30% 分支**。常量 `TRAIN_MILESTONE_INVENTION_PROBABILITY_BP`
   保留了，但**目前没有生产者**——本仓没有训练里程碑事件。这是记录在案的缺口，不是遗漏。

## 8. 未验证的东西

1. **没有投影、没有 `app-api` 路由、没有 UI**。工坊、发明、动力等级在本批里没有消费者，
   只有测试在读。
2. **发明不改变任何产量**。`efficiency_bp` 是装饰值，`production_system` 不读它。
   「蒸汽机械让产量上升」这件事**在本仓还不成立**。
3. **没有接入 `world-ai`**。
4. **没有旧引擎的逐字节等价性验证**。§7 的九条偏差是**阅读**得出的。
5. **单 seed**。集成测试用固定构造的世界；没有 fuzz、没有长跑、没有多 seed 统计。
6. **Windows only**。无 WSL、无 docker，跨平台确定性仍未取证。
7. **`Narrative::events` 仍无裁剪机制**，本批又加了 4 种 kind，且 `industry_system`
   每年可写至多 4 条（建坊/扩建/发明/升级各一）。**长跑世界的事件日志继续无界增长。**
8. **没有资源消耗**。建坊不花粮食、不占木材，`MIN_FOOD_FOR_WORKSHOP` 只是一道**门槛**，
   不是一次**支付**。这是刻意的：真支付需要新的 mutation 与新的守恒证明，属后续 job。
9. **`Economy` 被声明为 `reads` 但本批没有真的读它**（资源闸门读的是
   `physical.locations[..].food_stock`，不是市场账本）。lens 表按"这个系统会碰哪个 section"
   声明，本批按保守方式声明了它；这是**过度声明**，记录在案。

## 9. 结论

JOB-0045 的**施工**已完成：`IndustrySystem`（37）落地，四种定长事实成事实，
两道闸门（科技、资源）都接在既有内核数据上，9/9 变异全红，六条门禁全绿，两条金样未重生成，
`SchemaVersion` 仍是 5。

但 CAP-046 的能力判定仍是 **partial**：没有界面、没有投影、没有 AI 接入、发明不改变产量、
没有旧引擎等价性、无跨平台取证。据本文件把 CAP-046 判为 `complete` 是错的。
