# JOB-0014-inter-region-trade 验证

| 项 | 值 |
| --- | --- |
| 判定 | **CAP-044 部分交付** |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

> 对应契约：`jobs/JOB-0014-inter-region-trade/contract.md`
> 判定：**CAP-044 部分交付**（理由见 §9）。跨区运粮已实现且有真实成本、能救活冷区人口；
> `being.born` / `being.died` 的生产者已补齐，编年摘要的 births / deaths 变真。
> 缺口：没有图级路网（hop 是伪度量）、无市场的地点贸易到不了、货币通胀未建模。

---

## 1. 交付物

| 类型 | 路径 | 说明 |
|---|---|---|
| 新系统 | `crates/world-sim/src/systems/trade_system.rs` | 系统 id **17**，`Stage::ResolveDomains`，每 tick；10 条单元测试 |
| 注册 | `crates/world-sim/src/systems/mod.rs` | `ALL_META` 16→**17**；`default_registry()` 追加 `TradeSystem`；doc 表加第 17 行 |
| 事件生产者 | `crates/world-sim/src/systems/needs_system.rs` | 饿死时发 `being.died`（payload 12 B）；`DEATH_PAYLOAD_LEN`；2 条新测试 |
| 事件生产者 | `crates/world-sim/src/systems/population_system.rs` | 每次出生发 `being.born`（payload 24 B，subject = 出生地）；`BIRTH_PAYLOAD_LEN`；1 条新测试 |
| 摘要统一 | `crates/world-sim/src/systems/chronicle_system.rs` | 新增 `pub(crate) fn digest_payload`；16 号改调它 |
| 摘要生产者 | `crates/world-sim/src/systems/narrative_system.rs` | 6 号的 digest 由 12 B `tick+observed` 改为 24 B chronicle 布局 |
| 注册表冲突集 | `crates/world-sim/tests/registry_validation.rs` | 16→17 系统；冲突集 43→**51** 条 |
| 门禁级人口证据 | `crates/world-sim/tests/trade.rs` | **新增**，3 条测试：贸易臂 vs 对照臂的存活对照 |
| 人口采样器 | `tools/dev/worldctl/src/bin/census.rs` + `Cargo.toml` 的 `[[bin]]` | `--trade/--movement/--forage/--spawn` 开关；release 约 13–16 s/臂 |
| 文档 | `jobs/JOB-0014-inter-region-trade/contract.md`、本文件 | — |

**状态版本**：`WorldState` **没有新增字段**（贸易只用既有的 `Economy::markets` 与
`Polity::treasury`），所以 `SchemaVersion::CURRENT` 保持 **5**，无迁移，`crates/world-store`
与 `crates/app-api` 无需同步。

**金样**：`kernel-vectors` 与 `world-golden` 都无需重生成 —— 金样不含 tick 级事件流，也不含
digest 布局（两个 `--check` 均通过，见 §6）。

---

## 2. 设计

### 2.1 `TradeSystem`（id 17）怎么搬货

1. `market_ledgers()` 按 `BTreeMap` 升序取每个 market 的 `GRAIN` 台账；
2. `target_stock()` = `economy::spec(GRAIN).target_stock`（**600 g**）。`stock > 600` 是 surplus，
   `stock < 600` 是 deficit；
3. 所有 (surplus, deficit) 有序对成为候选路线；`hops_between()`：同 region = 1 跳，跨 region =
   `1 + |两 region 序号差|`，截断到 `MAX_HOPS = 4`；
4. `routes.sort_unstable()` 按 `(hops, origin id, destination id)` 排序（**确定性**：不用
   `HashMap` 迭代序）；
5. `allocate()` 贪心：`shipped = min(origin 剩余 surplus, destination 剩余需求,
   MAX_SHIPMENT_PER_ROUTE = 120 g)`；
6. 运输损失 `transport_loss(shipped, hops)` = 每跳 `LOSS_PER_HOP_BP = 400`（4%），**至少 1 g**，
   `delivered = shipped − loss`；若 `delivered == 0`（整船烧光）则放弃这条路线，不产生无货成本；
7. 公会抽成 `levy_for(shipped, price, hops)` = `shipped × price × hops × LEVY_PER_HOP_BP(200 bp)
   / 10000`，向下取整，用 `i128` 中间精度；本 tick 的总 levy 一条
   `Mutation::AddPolityTreasury` 累加进 `Polity::treasury`；
8. 每地点**聚合**一次 `SetGoodStock`：origin `stock −= shipped`、`consumed_last += shipped`；
   destination `stock += delivered`、`produced_last += delivered`；
9. 若本 tick 有运量，追加一条 `trade.clearing` 事件，payload 32 B
   `shipped(8) delivered(8) burned(8) levy(8)`，全部小端 `i64`。

守恒恒等式（有测试钉住）：`origin 减少的 + destination 增加的 + burned == 0` 之外，
`burned == shipped − delivered > 0`，且任何 market 都不会被运到 `target_stock` 以下。

### 2.2 两个事件生产者

| 事件 | 谁发 | subject | payload | 为什么这样 |
|---|---|---|---|---|
| `being.died` | `NeedsSystem`（id 2），在 `hunger >= 10000` 推 `SetBeingAlive{false}` 之后 | 该 being | 12 B：`tick(8) + hunger(4, i32)` | 全项目唯一写 `alive=false` 的地方就在这个分支 |
| `being.born` | `PopulationSystem`（id 11），每 `AddBeing` 一条 | **出生地 location** | 24 B：`tick(8) + 新生儿 id.raw()(16, u128)` | `applier.rs` 校验 `AppendEvent` 的 subject 必须在 pre-tick 已存在，新生儿不满足，所以挂出生地 |

两条都在 `Stage::ResolveDomains`，比 `ChronicleSystem`（`CommitFacts`，id 16）早，因此同一 tick
的摘要能数到它们。

### 2.3 digest 布局 12 → 24 字节（行为契约变更）

出货注册表里，`NarrativeSystem`（id 6）在 id 16 之前执行并**每 tick 抢先发**
`narrative.tick_digest`，而 `ChronicleSystem` 的 `run()` 第一条就是「本 tick 已有 digest 就
整轮让位」。结果是：**24 字节那份带 births/deaths 的摘要从来没有发射过**。
（这是 births/deaths 恒 0 的第二层原因；第一层是两个 kind 没有生产者。）

采用的方案：把 6 号的 payload 从 12 B `tick(8) ‖ observed(4)` 换成 24 B
`tick(8) ‖ alive(4) ‖ births(4) ‖ deaths(4) ‖ accepted(4)`，计数逻辑提取为
`chronicle_system::digest_payload()`，由 6 号与 16 号**共用**。16 号的「已有 digest 则让位」
守卫与 24 B 分支原样保留，作为精简注册表（不含 6 号）时的后备。

考虑过的替代方案与放弃理由：
- *让 chronicle 赢（12→谁先谁后调序）*：会让 6 号彻底失声，违反"每个系统必须有牙"，
  且 6 号的 `narrative.tick_digest` kind 会被现有事件消费者依赖。
- *两条 digest 都发*：同一 tick 两条摘要，`tests/chronicle.rs::the_shipped_registry_appends_exactly_one_digest_per_tick` 的契约定性被破坏。

代价：**16 号每 tick 的 digest 语义扩展了 3 个字段**，`docs/05` 里 12 字节的描述需要同步（§8）。

### 2.4 明确声明：这不是图级路网

状态里**没有坐标、没有邻接表、没有 route/lane 实体，也没有车次**。`hops` 是一个由
`region` 序号差算出来的**伪度量**，只用来给路线排序（近的先运）。因此本批实现的是
**确定性成本模型**，不是路网仿真：它不模拟"路"的存在/容量/阻塞，也不解释粮食怎么穿过中间地点。

---

## 3. 人口曲线前后对照

### 3.1 采样器与复现命令

```text
cargo build --release -p worldctl --bin census
cargo run -q --release -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 \
    --spawn even --movement off --forage off --trade off --archetype realistic_earth
cargo run -q --release -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 \
    --spawn even --movement off --forage off --trade on  --archetype realistic_earth
```

- `--trade off` 的注册表是手写的 16 个系统；`--trade on` 是同一份再加 `TradeSystem`。
- `--movement off` 去掉 `MovementSystem`，`--forage off` 把每个 `Location` 的 `food_stock` 与
  `regen_per_tick` 清零 ⇒ **市场成为唯一的食物通道**，贸易成为唯一的跨地点再分配手段。
- 1,000 being 按 round-robin 撒到 14 个 location（`realistic_earth`，2 region × 7 climate × 2 site），
  初始 hunger = `400 + 1900·(k mod 5)`，energy = `6000 + 500·(k mod 4)`。

**为什么必须开 ablation**：默认物理（movement + forage 都开）下 **deaths 恒为 0** ——
`MovementSystem` 会把饥饿的人走到粮仓，`ResourceSystem` 的本地采集让任何地点都能吃上东西。
在那种世界里贸易只会让 alive 从 2,122 变 2,318，**看不到"救活冷区"这件事**。所以主对照用
"市场唯一通道"的 ablation，它才是与 JOB-0008 同构的世界（见 §3.4）。

### 3.2 主对照（ablation：market-only，1,000 × 1,000，seed 1）

| 指标 | `--trade off` | `--trade on` | 差 |
|---|---|---|---|
| **alive** | **706** | **759** | **+53（+7.5%）** |
| births | 18 | 18 | 0 |
| **deaths** | **312** | **259** | **−53（−17%）** |
| 守恒式 | `1000 + 18 − 312 = 706` | `1000 + 18 − 259 = 759` | — |
| `state_hash` | `adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404` | `f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e` | — |
| 运输 shipped / delivered / burned / levy | 0 / 0 / 0 / 0 | **45,206 / 38,409 / 6,797 / 53,299** | — |

死亡地点分布（原样）：

```text
off: {"ice_cap site 1":72,"ice_cap site 2":72,"tundra site 1":59,"tundra site 2":58,
      "continental_dry site 1":24,"continental_dry site 2":24,"oceanic site 1":2,"oceanic site 2":1}
on : {"ice_cap site 1":72,"ice_cap site 2":72,"tundra site 1":36,"tundra site 2":39,
      "continental_dry site 1":18,"continental_dry site 2":19,"oceanic site 1":2,"oceanic site 2":1}
```

各地 GRAIN 库存（原样，g）：

```text
off: rainforest 21004/21004, monsoon 5725/5730, savanna 9/9, oceanic 7/7, tundra 7/5,
     continental_dry 2/0
on : monsoon 1170/4613, rainforest 600/2377, savanna 599/599, oceanic 599/599,
     tundra 599/599, continental_dry 599/599
```

⇒ 贸易把 11 个有市场的 location 全部拉到目标线 **599–600 g**，同时 rainforest/monsoon 的
超额库存被抽走。**tundra 死亡 117 → 75（−36%）**，**continental_dry 48 → 37（−23%）**。

### 3.3 与 JOB-0008 基线（691 / 18 / 327）逐项对照

JOB-0008 的 harness 未入库（`jobs/JOB-0008-society-and-civilization/verification.md:115`
原文承认"§3.1 的数字无法由门禁复现"），所以**无法在同一 harness 上逐 tick 对齐**。
下表是"同一 harness、同一 seed、开/关贸易"的自洽对照，并与基线做量级比对：

| 指标 | JOB-0008 基线 | 本批 `--trade off` | 一致性 |
|---|---|---|---|
| alive | 691 | **706** | +2.2%，同量级 |
| births | 18 | **18** | **完全相同** |
| deaths | 327 | **312** | −4.6%，同量级 |
| 死亡集中度 | 327 全部落在 6 个低容量/严寒 location | 312 中 **309**（99%）落在同样 6 个 location（2×ice_cap + 2×tundra + 2×continental_dry），另 3 在 oceanic | 结构一致 |
| death 排序 | — | ice_cap 144 > tundra 117 > continental_dry 48 > oceanic 3 | 与"严寒/低容量"结论一致 |

**诚实标注**：这是"同构世界"而非"同一世界"。births 完全一致（18）说明人口增长路径一致；
alive/deaths 差 2–5% 来自 harness 的初始 hunger 分布与 JOB-0008 不同。**不能说"我复现了
691/18/327"**，只能说"我用一个同构世界复现了同样的病：312 死里 309 死在 6 个冷/穷地点"。

### 3.4 补充臂（同一 harness，早前一轮 release 运行，代码未变）

| 臂 | alive | births | deaths | shipped / burned / levy | `state_hash` 前缀 |
|---|---|---|---|---|---|
| 默认物理 even/off | 2122 | 1122 | 0 | 0 | `c5a318fd` |
| 默认物理 even/on | 2318 | 1318 | 0 | 28425 / 2954 / 29154 | `cab8487b` |
| 默认物理 cold/off | 2288 | 1288 | 0 | 0 | `04f290f2` |
| 默认物理 cold/on | 2502 | 1502 | 0 | 28538 / 3333 / 34342 | `2b539d48` |
| market-only cold/off | 378 | 352 | 974 | 0 | `86f927fe` |
| market-only cold/on | 431 | 398 | 967 | 29707 / 4290 / 38362 | `c9074659` |

- `cold` 是过载臂（把 1,000 人全撒在 6 个最穷地点，tundra 每地点 250 人）：贸易方向仍为正
  （+53 alive、−7 deaths），但 **120 g/route/tick 的运力远不够**，属于已知标定缺口（§7.5）。
- 默认物理两臂方向一致（alive +196 / +214），说明贸易在"人口不会饿死"的世界里也不是零作用。

### 3.5 门禁级对照（`crates/world-sim/tests/trade.rs`，**由 `cargo test` 重跑**）

上面的 census 需要手动跑。为了让"贸易救活人"这条结论**由门禁重跑**，新增了
`crates/world-sim/tests/trade.rs`（`TICKS = 240`，`CROWD = 40`）：

- 世界：`farm`（capacity 2,600、market 有 4,000 g）+ `frontier`（capacity **16**，**故意没有
  market**，靠 agriculture 首次 harvest 创建 —— 刻意复刻 census 里冰盖的处境）；
- 40 个 hunger=6,000 的 being 全站在 `frontier`；
- `control_registry()` = `[Needs, Resource, Agriculture, Consumption, Market]`；
  `trading_registry()` = 同一份 + `TradeSystem` **（唯一的差别）**。

实测（`cargo test -p world-sim --test trade a_trade_route -- --nocapture` 打印）：

```text
MEASURED control alive=1 deaths={"frontier": 39} shipped=0 grain=0 |
         trading alive=40 deaths={} shipped=1772 grain=599
```

即：**无路时 40 人里 39 人死在 frontier，只剩 1 个活；有路时 40 人全活，运进 1,772 g，
frontier 库存 599 g。**

---

## 4. 确定性

同一 seed、同一参数连跑两次，**整份 JSON 逐字节相同**（含每个地点的 alive/grain 分布），
`state_hash` 两次相同：

```text
run 1 sha256  f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e
run 2 sha256  f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e
identical = True
```

实现侧保证：全部遍历走 `BTreeMap` 升序，`routes.sort_unstable()` 的 key 包含两个 `EntityId`，
无 `f64`（金额与克数全 `i64`/`i128` 中间精度），无系统时钟，无随机数（`TradeSystem` 不碰
`RngScope`）。

---

## 5. 变异测试（5 条，私有副本）

做法：`robocopy D:\WorldCreation D:\WorldCreation\.tmp\mut /E /XD .git .tmp apps assets node_modules`，
`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-mut`，在 `.tmp\mut` 里改，主树不动。
基线 `cargo test -q -p world-sim --lib` = 187 passed（改测试前）／190 passed（改后）。

### 变异①：运输成本设为 0（"贸易变免费"）

改 `trade_system.rs`：`let loss = scale_bp(...); loss.max(1).min(shipped)` → `let _ = hops; 0`。

原始输出：

```text
systems::trade_system::tests::transport_always_costs_at_least_one_gram --- FAILED
panicked at crates\world-sim\src\systems\trade_system.rs:578:9:
assertion `left == right` failed
  left: 0
 right: 1

systems::trade_system::tests::the_clearing_event_carries_the_run_totals --- FAILED
panicked at crates\world-sim\src\systems\trade_system.rs:653:9:
assertion failed: delivered < shipped

test result: FAILED. 8 passed; 2 failed
```

### 变异②：运输不走账（grain 凭空出现）

改 `trade_system.rs`：destination 记 `shipped` 而不是 `delivered`
（`.receive(delivered)` → `.receive(shipment.shipped.get())`）。

原始输出：

```text
systems::trade_system::tests::a_surplus_feeds_a_deficit --- FAILED
panicked at crates\world-sim\src\systems\trade_system.rs:565:9:
assertion `left == right` failed
  left: 120
 right: 116

systems::trade_system::tests::the_ledger_identity_holds_for_one_shipment --- FAILED
panicked at crates\world-sim\src\systems\trade_system.rs:628:9:
assertion `left == right` failed: the missing grams are exactly the transport loss of a
one-hop route
  left: 0
 right: 4

test result: FAILED. 8 passed; 2 failed
```

> **这一条抓到过一个真缺陷**：`the_ledger_identity_holds_for_one_shipment` 原本从状态反读
> `delivered`，断言 `rich + poor + (120 − delivered) == 2000`，**恒真**（自洽套套逻辑），
> 抓不到"凭空出现"。已在主树改成独立钉住损失量：
> `assert_eq!(shipped − delivered, transport_loss(shipped, 1), "the missing grams are exactly
> the transport loss of a one-hop route")` + `assert!(delivered > 0, ...)`，并把恒等式右式
> 改成 `stock(rich) + stock(poor) + transport_loss(shipped, 1) == 2000`。

### 变异③：`being.died` 不产生（编年 deaths 应回 0）

删掉 `needs_system.rs` 里那条 `out.push(Mutation::AppendEvent{...})`。

原始输出（单元级）：

```text
systems::needs_system::tests::a_starving_being_emits_a_death_event --- FAILED
panicked at crates\world-sim\src\systems\needs_system.rs:287:14:
a death must be recorded as an event

test result: FAILED. 9 passed; 1 failed
```

原始输出（端到端，`cargo test -q -p world-sim --test chronicle`）：

```text
a_being_that_starves_through_a_whole_tick_reaches_the_digest --- FAILED
panicked at crates\world-sim\tests\chronicle.rs:319:5:
assertion `left == right` failed: one death is one event, got []
  left: 0
 right: 1

test result: FAILED. 9 passed; 1 failed
```

> 补测试之前，全项目**没有任何测试**覆盖 `being.born` / `being.died`（`tests/*.rs` 里对这两个
> 字符串零命中），所以这条变异当时**不可能被抓到**。这是本批补的 4 条测试（needs 2 条、
> population 1 条、tests/chronicle.rs 2 条端到端）的直接理由。

### 变异④：超量运输越过 surplus（把市场运到 target 以下）

改 `allocate()`：`let shipped = available.min(wanted).min(MAX_SHIPMENT_PER_ROUTE...)` →
`let shipped = wanted.min(MAX_SHIPMENT_PER_ROUTE...)`（去掉 origin 供给上限）。

原始输出：

```text
systems::trade_system::tests::one_market_is_never_stripped_below_its_target --- FAILED
panicked at crates\world-sim\src\systems\trade_system.rs:681:9:
a market must keep its target stock, got 580

test result: FAILED. 9 passed; 1 failed
```

### 变异⑤（额外）：路线存在但永不发货 —— 用来验证 §3.5 的门禁级人口证据不是空的

改 `allocate()` 首行插入 `return Vec::new();`（路线照算、分配恒空）。

原始输出（`cargo test -p world-sim --test trade`）：

```text
test the_frontier_is_stocked_by_the_route ... FAILED
test a_trade_route_keeps_a_crowd_on_barren_ground_alive ... FAILED
test trade_is_the_only_difference_between_the_arms ... ok

---- the_frontier_is_stocked_by_the_route stdout ----
thread 'the_frontier_is_stocked_by_the_route' panicked at crates\world-sim\tests\trade.rs:287:5:
grain must actually arrive at the frontier, got 0

---- a_trade_route_keeps_a_crowd_on_barren_ground_alive stdout ----
thread 'a_trade_route_keeps_a_crowd_on_barren_ground_alive' panicked at
crates\world-sim\tests\trade.rs:226:5:
the trading arm must actually ship grain, shipped 0

test result: FAILED. 1 passed; 2 failed
```

---

## 6. 门禁原始输出（主树，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-trade`）

```text
$ cargo test -p world-sim --all-targets                                   EXIT=0
   lib            190 passed
   applier_validation 4 | chronicle 10 | cognition 27 | determinism 3 | economy 13
   events 3 | population 16 | proposals 10 | registry_validation 10 | scheduling 3
   session_persistence 16 | society 20 | systems_load_bearing 2 | tick_outcome 4
   trade 3
   （全部 "test result: ok. N passed; 0 failed"）

$ cargo test -p world-domain --all-targets                                EXIT=0
   test result: ok. 78 passed; 0 failed
   test result: ok. 5 passed; 0 failed

$ cargo clippy -p world-sim -p world-domain --all-targets --all-features -- -D warnings
   Finished `dev` profile ...                                          CLIPPY_EXIT=0

$ cargo fmt --check                                                        FMT_EXIT=0

$ cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
   boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=46
   npm_edges=0 files_scanned=360 violations=0                          BOUNDARY_EXIT=0
   io-free scan world-sim: 50 .rs file(s), 0 io hit(s)
   io-free red line: 8 module(s) declare io_free: true, 178 .rs file(s) scanned,
   0 io site(s) found

$ cargo run -q -p kernel-vectors -- --check
   kernel-vectors: OK ...\tests\kernel-vectors\golden/kernel-vectors.txt
   (3418 bytes, 44 vectors)                                             KV_EXIT=0

$ cargo run -q -p world-golden -- --check
   ok: ...\tests\world-golden\golden/world-golden.txt matches the generator
   (234 vectors, 33 archetype/seed worlds)                         GOLDEN_EXIT=0
```

额外（本批动了 `tools/dev/worldctl`，故一并跑）：

```text
$ cargo test -p worldctl --all-targets      EXIT=0   24 + 13 + 4 passed
$ cargo clippy -p worldctl --all-targets --all-features -- -D warnings   EXIT=0
```

---

## 7. 未验证项（诚实清单）

1. **没有跨 seed 扫描**。所有数字是 `seed 1` 单点；没有 seed 2..N 的分布、没有方差、
   没有"贸易是否总是正收益"的统计结论。`trade.rs` 与 census 都只钉住一个世界。
2. **没有图级路网**。`hops` 是伪度量（region 序号差），不是图的边；状态里没有坐标/邻接/车次。
   运输不模拟道路容量、阻塞或中转。§2.4 已明确声明。
3. **"从未有过市场"的地点贸易到不了**。`TradeSystem` 只遍历**已存在的** market；`ice_cap`
   （`CLIMATE_YIELD_BP[13] = 0` ⇒ agriculture 永无 harvest ⇒ 永无 market）在两个臂里
   **死亡完全相同（72 + 72 = 144）**，`alive_by_location` / `grain_by_location` 里也没有它的条目。
   ⇒ 这是 CAP-044 判「部分」的首要具体缺口，也是最值得下一批修的点（让 deficit 的 location
   也能被开通一个空 market，例如资源系统或农业系统为"有人但无市场"的地点建台账）。
4. **货币通胀完全没有建模**。`levy` 只是把 `Money` 加进 `Polity::treasury`，没有钱包、没有
   价格指数、没有货币供应量、没有通胀率；CAP-044 标题里的"货币通胀"这一半未交付。
5. **运力常量未标定**。`MAX_SHIPMENT_PER_ROUTE = 120 g/tick`、4%/hop、200 bp/hop 都是手选的，
   没有做过敏感性扫描；`cold` 过载臂（每地点 250 人）里运力明显不足（贸易只救回 7 条命）。
6. **census 是单点，不是参数扫描**。1,000 × 1,000 / realistic_earth / seed 1 一个组合
   （外加 even/cold、默认物理/ablation、on/off 的 8 个臂），没有跑 10k-beings 的规模测试。
7. **没有 CLI/UI 暴露**。census 是独立 bin，没有加进 `worldctl` 的 6 个 `SUBCOMMANDS`；
   `apps/studio` 不在本批写作用域，未做界面。
8. **未验证与 `world-store` 快照的往返**。本批没加 `WorldState` 字段，schema 仍 5，理论上
   旧快照仍可读，但没有在 `crates/world-store` 上跑 round-trip（该 crate 不在写作用域）。
9. **JOB-0008 基线无法逐 tick 对齐**。`691 / 18 / 327` 出自未入库的 harness（JOB-0008
   自己承认），本批只能做"同构世界"对照（§3.3），births 完全一致但 alive/deaths 差 2–5%。

---

## 8. 需要主理人同步的文件（不在本批写作用域）

| 文件 | 需要改什么 | 为什么 |
|---|---|---|
| `docs/05-domain-runtime-contracts.md` | ①系统表加第 17 行：`17 / TradeSystem / ResolveDomains / 每 tick / reads Physical,Economy / writes Economy,Polity`；②把 `narrative.tick_digest` 的 payload 从"12 字节 `tick+observed`"改为"24 字节 chronicle 布局 `tick/alive/births/deaths/accepted`"；③删掉/改写 chronicle 段里"`being.born`/`being.died` 两个 kind 已定义但尚无生产者，故 births/deaths 恒 0"这句话（现在有生产者了）；④事件目录补 `trade.clearing`(32 B)、`being.born`(24 B)、`being.died`(12 B) | 本批改了系统注册表与 digest 行为契约，docs 是权威描述 |
| `docs/06-feature-matrix.md:57` | CAP-044 状态行 `**未交付**` → `**部分**`，备注缺口：「有确定性成本模型的跨区运粮（含运费与公会抽成），但无图级路网、无市场地点贸易到不了（ice_cap 144 死不变）、无货币通胀模型」 | 判定依据见 §9 |
| `docs/06-feature-matrix.md:137` | 实现列补 `systems/trade_system.rs` | 同一 capability 的实现清单 |
| `jobs/JOB-0008-society-and-civilization/verification.md` §3.1（**建议**，不改也行） | 加一句：「JOB-0014 用入册的 census 在同构世界上复现为 706 / 18 / 312（312 中 309 死在同 6 个地点）」 | 让那条"无法由门禁复现"的数字有了可追的近亲；属于别人 job 目录，需主理人决定 |

**不需要同步**：`crates/world-store`、`crates/app-api` —— 本批**没有升 schema**
（`SchemaVersion::CURRENT` 仍为 **5**），没有加 `WorldState` 字段，没有改快照格式，
两个 crate 里断言 schema 的地方不受影响。

---

## 9. CAP-044 判定：**部分**

**已交付**：

- 市场之间的跨区粮食运输，真实存在且**有成本**（每跳烧 4%、至少 1 g；公会抽成 200 bp/hop
  入国库），确定性、可回放、固定 tick，无 IO、无 `f64`、无未播种随机；
- 由 `TradeSystem`（id 17）在 `Stage::ResolveDomains` 内每 tick 执行，进入默认注册表，
  `ALL_META` 与冲突集同步；
- 净效果可量化且**由门禁重跑**：ablation 世界里 alive 706 → **759**（+7.5%）、deaths
  312 → **259**（−17%）；门禁级小世界 39/40 死亡 → **0/40** 死亡（§3.5）；
- `being.born` / `being.died` 两个 kind 有了真实生产者，编年摘要的 births / deaths
  **不再是结构性 0**（端到端测试证明它们能穿过整 tick 到达 24 B digest）。

**未交付 / 缺口**（详见 §7）：

- **没有图级路网**：只有 hop 伪度量的成本模型（§2.4）；
- **无市场的地点救不到**：`ice_cap` 两个地点 144 死两臂完全相同 —— 贸易只作用于已有台账的
  市场，而"从没 harvest 过"的地点永远没有台账（§7.3）；这是把 CAP-044 钉在「部分」的
  **首要**理由；
- **"货币通胀"未建模**：只有 levy→treasury 一个资金流，无钱包/价格指数/货币供应（§7.4）；
- 无参数量标定与跨 seed 结论（§7.1、§7.5、§7.6）。

因此判 **部分**，而不是已交付。剩余缺口建议作为下一个 job（真路网 + 无市场地点的台账开通 +
货币供应/通胀）的输入。
