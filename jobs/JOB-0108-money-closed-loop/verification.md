# JOB-0108 验收记录：钱的闭环

> 本文分「已实测 / 推断 / 未验证 / 偏差 / 剩余风险」五段（仓库 AGENTS.md 要求）。凡标「已实测」的都有命令或探针输出为凭；没跑过的写「未跑」，不拿推断顶替。

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0108 |
| 名称 | 钱的闭环 |
| 回滚点 | `12d8e29`（JOB-0104 的绑定提交） |
| 实现提交 | 见 §8 |

## 2. 已实测

### 2.1 交付物

| 文件 | 改动 |
| --- | --- |
| `crates/world-sim/src/systems/consumption_system.rs` | 删 `wallets`/`revenue` 两张按人/按地的散表，改 `deltas` + `revenue_by_location`；吃完之后按地点抽税、余额按 `wage_weight` 发本地在职者，余数进国库 |
| `crates/world-sim/src/systems/market_system.rs` | 删 `WAGE_SHARE_BP`、`wage_pool`、`tax_by_location` 与整个 `Wage` 阶段；`META` 写面只留 `StateLens::Economy` |
| `crates/world-sim/src/systems/trade_system.rs` | 删 `totals.levy` 的直接入账，改 `levy_by_origin` 逐出发地分摊、扣钱包见底、实收额进国库 |
| `crates/world-sim/src/systems/law_system.rs` | 新增 `charges` 表，罚金从当事人钱包扣，实收额进国库 |
| `crates/world-sim/src/systems/bureaucracy_system.rs` | 未查获的赃款进官员钱包（`SetBeingPurse`），`META` 补 `Economy`/`Polity` |
| `crates/world-sim/src/inflation.rs` | `MoneySupply` 增加 `purses`；`total()` 只数国库与钱包 |
| `crates/app-api/src/materialise.rs` | 新增 `GENESIS_PURSE = 1_000`，造人时给每人一笔开局钱包 |
| `tests/population/tests/money.rs` | 判据改成「600 tick 增长恰好为 0」 |
| `crates/world-sim/tests/{charter,economy,inflation}.rs` | 旧断言按新语义改写 |
| `crates/world-sim/tests/registry_validation.rs` | 冲突表 715 → 726 |
| `tests/population/baseline.json` | 六组 `levy` 与 `state_hash` 重钉 |

### 2.2 钱的四条路（改造前后）

| 路 | 改造前 | 改造后 |
| --- | --- | --- |
| 饭钱 | 整笔进国库，国库按 `WAGE_SHARE_BP` 发工资，发不出去就留在国库 | 按税率抽一份进国库，其余按技能权重发给本地在职者；余数与无人可收的部分进国库 |
| 商队抽成 | 按「运量 × 价 × 每跳税率」算出名义额直接加进国库 | 从出发地居民钱包里扣，扣到零为止，实收额进国库 |
| 罚金 | 直接加国库（凭空多出来） | 从当事人钱包扣，实收额进国库 |
| 贪污 | 国库减一笔，赃款凭空消失 | 国库减、官员钱包加，总量不变 |

四条路改造后，任何一条都在某个人或国库身上有对应的减项，货币总量只在开局造币时变一次。

### 2.3 开局钱包与守恒

- `materialise` 给每个居民发 1,000 文，居民数 × 1,000 = 开局总量（1,000 人口的 `realistic_earth` 就是 36,000 文）。
- 探针逐 tick 打总量（临时 `tests/population/tests/probe_money.rs`，已删）：改造前 `opening=36000`、**tick 24 掉到 35,920（treasury=303, purses=35,617）**，此后继续掉；改造后 600 tick 一直是 36,000。
- 掉的那 80 文查到最后是 `bureaucracy_system::write_corruption`：它只往 ChangeSet 推了 `AddPolityTreasury { delta: -embezzled }`，赃款没有去处。两个官员各偷 10..=50 文（`MAX_CORRUPTION_PER_TICK = 2`），所以恰好 -80。
- 修好之后 `the_money_supply_grows_by_exactly_nothing` 通过：开局总量等于 `居民数 × 1,000`，600 tick 后增长为 0，且国库动过、不是所有钱包都还是开局额（防「世界死了所以守恒」）。

### 2.4 单测

| 测试 | 断言 |
| --- | --- |
| `consumption_system::a_meal_pays_tax_to_the_treasury_and_wages_to_the_local_workers` | 9,000 饥饿、200 克粮、价 20、税 5%：国库进账恰为 `饭钱 × 5%`，吃饭者钱包 = `1,000 - 税`（他既是食客也是唯一在职者，所以拿回扣税后的货款） |
| `market_system::a_market_never_touches_a_purse_or_the_treasury` | 跑一整轮市场，`AddPolityTreasury` 与 `SetBeingPurse` 一条都没有（三条旧测试合并而来） |
| `law_system::a_fine_comes_out_of_the_offenders_purse` | 钱包 500、罚金 10：国库 +10、钱包 490 |
| `law_system::a_fine_stops_at_an_empty_purse` | 钱包 3、罚金 10：国库 +3、钱包 0 |
| `inflation::the_supply_is_the_treasury_plus_every_purse` | 53,299 国库 + 7,000 钱包 = 60,299，`levied` 不再进总量 |
| `inflation.rs::a_treasury_that_collected_tax_is_part_of_the_supply` | 税进国库之后，总量 = 国库 + 钱包 |
| `inflation.rs::the_money_stays_fixed_while_the_harvest_grows_so_the_index_falls` | 钱守恒而粮每天进账，指数必须下跌：实测 36,223,681 → 21,002,887 |
| `economy.rs::a_market_settles_its_window_without_touching_purses_or_the_treasury` | 只跑市场系统：国库一位不动、钱包总额 0、`consumed_last` 归零（原本断言「税从国库发工资」，已整条重写） |
| `charter.rs::a_chartered_location_trades_and_moves_money` | 4 个居民各 1,000 文、各吃 5 克 × 20 文：成交 400、税 20 进国库、余额 380 分 4 人各 95 → 钱包 995、国库 20，且 `钱包总额 + 国库 == 4,000` |
| `trade_system::a_run_that_ships_pays_the_levy_into_the_treasury` | 出发地居民 500 文，发货后钱包 = `500 - 抽成`，抽成进国库 |
| `bureaucracy_system::the_system_writes_the_chronicle_the_purse_and_the_treasury` | 写面含 `Narrative`/`Economy`/`Polity` 三个镜头 |

### 2.5 金样

| 金样 | 旧值 | 新值 |
| --- | --- | --- |
| 冲突表（`registry_validation.rs`） | 715 | **726**（官僚系统写面多了 `Economy`/`Polity`，与既有系统的镜头冲突各进一条） |
| 系统数 | 46 | 46（本工单没加系统） |
| 物化哈希（`REALISTIC_EARTH_SEED_ONE_STATE_HASH`） | `3bc50504…` | **`a41e05b6786679e7555f2dc0bb0b005d9845f97c2642859f4721d06d0f1891bc`** |
| kernel-vectors | 50 向量 / 4,086 B | **零 diff**（schema 未变、没加 `EntityKind`、分配器未变） |
| world-golden | 234 向量 / 33 世界 | **零 diff**（内容包未动） |
| schema | 17 | 17（只改了运行期数值，没改格式） |

物化哈希变的原因是 `purses` 从空表变成每人一笔——这是工单 A 目标里唯一改变世界初始状态的一步，人口曲线与物资读数逐位不变。

### 2.6 六组对照

| 对照 | alive/births/deaths | 旧 levy | 新 levy | 旧 state_hash → 新 |
| --- | --- | --- | --- | --- |
| trade_off | 691/20/329（不变） | 0 | **0** | `c6e7e8c8…` → `88cdff97…` |
| trade_on | 929/65/136（不变） | 6,754 | **1,373** | `e2a3721f…` → `74d0652c…` |
| movement_on | 932/65/133（不变） | 6,695 | **1,367** | `6d6ac569…` → `a1021433…` |
| world_live | 980/12/32（不变） | 6,661 | **83** | `7cc5ce47…` → `75045eee…` |
| forage_only | 976/36/60（不变） | 6,773 | **206** | `317c1916…` → `e1558346…` |
| nature_live | 913/65/152（不变） | 6,991 | **1,271** | `f348152e…` → `7371cb1d…` |

人口与物资读数一位没动，只有 `levy` 与 `state_hash` 变。`levy` 大跌的原因是语义换了：以前是「运量 × 价 × 税率」算出的名义额直接进国库，现在是向出发地居民真收，收得到多少记多少——`world_live` 只剩 83 文，说明那个世界里出发地居民大多是穷人，抽不出多少。这不是 bug，是以前那个数字本来就是假的。

`tests/population/baseline.json` 的 `job` 改成 `JOB-0108`，`reason` 末尾追加中文说明段（长度 9,031）。`cargo test --test baseline` **8 passed / 38.90 s**。

### 2.7 门禁

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0：**189 段 / 3,549 passed / 0 failed / 9 ignored**；contracts 27、studio 79 文件 / 1,166、python 689 in 22.04s、ui-class 865/743、kernel-vectors 50 向量 / 4,086 B、world-golden 234 向量零 diff |
| `just test-population` | exit 0：**9 段 / 21 passed**，109.0 s 墙钟（baseline 36.32 + budget 29.03 + coverage 0.93 + migration 10.95 + money 1.55 + movement 1.37） |
| `just test-replay` | exit 0：**16 + 4**（`session_persistence` 16、`worldctl` golden 4，含 `realistic_earth_seed_one_matches_the_golden_digest`） |
| `just test-e2e-rebuild` | exit 0：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.67s`，freshness ok、`list_worlds` 往返一次、干净退出 |

## 3. 推断（有依据但没单独测）

- **工资总额下降是必然的**。以前工资从国库发，国库的钱来自「名义抽税」，本质是印钞；现在工资只能从真收进来的饭钱里分。所以在没有交易的地方，工资就是 0——这与「有没有活儿干」是一致的，但本工单没有专门写一条对比测试。
- **`levy` 的数字从此可以当「谁真的付得起过路费」读**。推断依据是 `trade_system` 里改为按出发地居民余额扣取，且 `tests/population` 的六组读数与人口曲线完全脱钩。
- **第一个 tick 的饭仍然白吃**（OPEN-27）。本工单没改系统顺序，`consumption_system`(9) 仍早于 `market_system`(10)，所以开局那一 tick 的价格还是 0。这条缺口现在只影响一个 tick 的账面，不影响守恒（没人付钱也就没人扣钱）。

## 4. 未验证

- **没有跑过超过 600 tick 的守恒**。`money.rs` 只跑到 600 tick（与既有门禁一致），更长的世界里 `saturating_add` 与整数除法的余数吞吐是否仍然逐文守恒，未测。
- **没有验证过多地点同日抽成**。单测只覆盖一个出发地、一个市场；两个地点同一天都发货时，`levy_by_origin` 的分摊与 `SetBeingPurse` 的每 tick 唯一性是否冲突，靠代码阅读判断，未写测试。
- **没有验证钱包被两个系统同 tick 写**。`consumption_system`、`law_system`、`trade_system`、`bureaucracy_system` 都可能对同一个 `being` 推 `SetBeingPurse`，applier 会判 `DuplicateWrite` 而整步失败。四者在真实世界里是否真的会同 tick 命中同一人，未测（六组对照跑完没有报错，可作弱证据）。
- **没有验证新生儿的钱包**。出生不给钱，于是新生儿赤贫、不能吃饭付款，只能白吃。这是刻意留下的缺口，未做长期影响评估。
- **没有验证 `MoneySupply` 溢出路径在真实世界触发**。单测用构造的极值覆盖，真实六组里没接近上限。

## 5. 偏差（与设计或直觉不一致的地方）

1. **国库在开局是 0，不再是「有钱可发」的机构**。以前国库靠名义抽税自动充盈，现在只能靠真收。这改变了所有「国库发工资」的旧读数。
2. **`levy` 大幅下降**是语义修正而非回归，见 §2.6。
3. **贪官被查获时赃款哪也不去**（国库不减、钱包不加）。这等于「没偷成」，比「偷了又被追回」简单，也更保守。
4. **饭钱的余数进国库**。按权重分配必然有整数余数（几个人分不尽的零头），归国库而不是丢掉，保证守恒。
5. **`levied` 字段降级为历史读数**，仍会写但仍不进总量。留着是因为 `inflation` 的读数与归档里已经有这个字段，删掉要动 schema。

## 6. 剩余风险

- **`market_system` 的写面缩到只剩 `Economy`**，如果将来有人把税重新塞回市场，冲突表与镜头声明会一起漂。缓解：`the_registry_accepts_the_market_system_on_every_tick` 里显式断言「不含 Polity」。
- **四个人可能同 tick 写同一钱包**（见 §4）。一旦在长世界触发，表现是那一 tick 整步失败，而不是记账错误——会吵闹，不会静默出错。
- **新生儿赤贫**会让「世界跑得越久，穷人越多」，长期可能压低抽成与税基。本工单没有评估这个趋势。
- **`GENESIS_PURSE = 1,000` 是标定值**。它够一个居民吃很久（谷物 6 文/公斤），但没做过「给 100 或给 10,000 会怎样」的敏感度测试；改它会搬动物化哈希与全部六组基线。
- **没有回收口**。钱只增不减（除了开局那一笔的分配），长期世界里货币总量恒定而货物增加，指数会持续通缩——这是有意的，但没有「央行」来调节。

## 7. 复核入口

```
cargo test -p world-sim --all-targets
cargo test -p app-api
cargo test --manifest-path tests/population/Cargo.toml --test money
cargo test --manifest-path tests/population/Cargo.toml --test baseline
cargo run -p kernel-vectors -- --check
cargo run -p world-golden -- --check
```

## 8. 绑定

实现提交：`433bc6be578167fc13c861c85ef9ab28c5da7bf6`（「JOB-0108：钱终于能算清了」，21 文件 +1,067/−497）。

回滚点：`12d8e29`（JOB-0104 的绑定提交）。回滚之后世界没有开局钱包，货币层重新变成空转。

本文件在实现提交之后单独提交一次（绑定提交），只改这一个文件，用来把上面这些读数钉死在某个确定的代码版本上。
