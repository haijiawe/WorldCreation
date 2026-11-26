# JOB-0108 契约：钱的闭环

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0108 |
| 名称 | 钱的闭环 |
| 阶段 | 物质层之外的补课（不在 docs/12 的十个 job 里，但它不修，物质层的价格与工资都是空转） |
| 依赖 | JOB-0097 职业与劳动、JOB-0104 载具与物流 |
| 回滚点 | JOB-0104 的绑定提交 `12d8e29` |

## 2. 目标

- A. 关掉印钞口：税、工资、抽成、罚金、贪污这五条路，没有一条能在不给某个人扣钱的情况下让钱凭空出现或消失。
- B. 饭钱分账：居民吃饭付的钱留在本地——按市场税率抽一份进国库，剩下的按技能权重发给本地在职者。
- C. 抽成向出发地收：商队运货的抽成从出发地居民钱包里扣，扣多少记多少，扣不到就记 0。
- D. 罚金与赃款有去处：罚金从当事人钱包扣、贪污赃款进当事人钱包，国库不再单方面记账。
- E. 守恒可测：世界开局给每个居民一笔固定钱包（唯一造币点），此后 600 tick 货币总量增长必须**恰好为零**。

## 3. 范围与所有权

### Owned（本工单直接改）

- `crates/world-sim/src/systems/consumption_system.rs`：饭钱按地点归集，抽税进国库、余额按 `wage_weight` 发给本地在职者。
- `crates/world-sim/src/systems/market_system.rs`：删掉整个工资阶段与税额计算，只剩报价与结算；`META` 写面去掉 `StateLens::Polity`。
- `crates/world-sim/src/systems/trade_system.rs`：抽成按出发地分摊给居民，从钱包扣到见底，实收额进国库。
- `crates/world-sim/src/systems/law_system.rs`：罚金按当事人扣钱包，实收额进国库。
- `crates/world-sim/src/systems/bureaucracy_system.rs`：贪污赃款进官员钱包，`META` 写面补 `Economy` 与 `Polity`。
- `crates/world-sim/src/inflation.rs`：`MoneySupply` 增加 `purses`，`total()` = 国库 + 全部钱包。
- `crates/app-api/src/materialise.rs`：`GENESIS_PURSE` 常量与开局钱包。
- `tests/population/tests/money.rs`：判据从「涨得慢」改成「增长恰好为零」。
- 计数与金样：冲突表、物化哈希、六组 baseline。

### Forbidden（本工单不碰）

- 不做货币回收口：没有税收以外的销毁渠道，也没有「钱多到一定程度会怎样」。
- 不给新生儿发钱：出生继承钱包会让每生一个人就印一次钱，守恒立刻失效（写进 docs/11）。
- 不做汇率与跨世界贸易：一个世界一种钱。
- 不改系统的 tick 顺序：`consumption_system`(9) 仍早于 `market_system`(10)，OPEN-27 的第一个 tick 白吃问题原样保留。

## 4. 输入与约束

1. 全世界只有一个造币点：`materialise` 给每个居民发 `GENESIS_PURSE`（1,000 文），此后所有钱只在人与人、人与国库之间转。
2. 一笔饭钱只能被分一次：先抽税、余额按权重发工资、整数余数与无人可收的部分进国库。
3. 工资只发给**在职**的本地居民（`Trade::is_employed()`），无业者与小孩不领。
4. 抽成与罚金都「扣到见底为止」：扣不满就按实收记，不允许把钱包扣成负数（`require_non_negative_money`）。
5. 同一个人的钱包一 tick 只能写一条 `SetBeingPurse`（applier 会判 `DuplicateWrite`）。
6. `MoneySupply::total()` 只数国库与钱包；`levied` 降级为历史读数，不再进总量（同一笔钱数两遍就是重复入账）。
7. 所有代码注释、文档与提交说明用中文（用户 m10599）。

## 5. 行为提取

| 场景 | 期望 |
| --- | --- |
| 居民吃一顿饭、付得起 | 钱进本地结算池：税进国库，其余按技能权重发给本地在职者 |
| 居民吃一顿饭、付不起 | 照吃，不付款，不进结算池（不饿死人，也不记账） |
| 本地没有在职者 | 整笔货款进国库 |
| 商队从某地发货 | 抽成按出发地居民钱包分摊扣取，实收额进国库 |
| 出发地居民钱包不够 | 扣到零，记实收；剩下的一分不收 |
| 有人被判罚金 | 从当事人钱包扣，实收额进国库 |
| 当事人钱包不足罚金 | 扣到零，国库只多这一点 |
| 官员贪污没被查获 | 国库减、官员钱包加，总量不变 |
| 官员贪污被查获 | 国库不动、钱包不动，只在编年史留一条 |
| 世界跑 600 tick | 货币总量与开局完全相同 |

## 6. 验收命令

```
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

四条都必须 exit 0；金样与六组对照按 verification.md 里记的新值重钉。

## 7. 交付物

- 代码：上表 Owned 全部文件。
- 单测：consumption 1 条新增、market 三条旧测试合并、law 2 条、inflation 2 条、economy 1 条重写、charter 1 条改写、money 1 条重写。
- 文档：`docs/09` OPEN-26 整节重写与 OPEN-27 补段、`docs/12` 阶段表、`docs/03` 设计与门禁行、`docs/06` CAP、`docs/11` 已知缺口、`README` 段落。
- 本目录的 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：工资从「国库发」变成「货款里分」，国库在开局没钱时不再垫付，工资可能比过去少。缓解：这正是要的语义——发不出工资的地方本来就没有产出。
- 风险：抽成从出发地居民钱包扣，穷地方可能一分抽不到，`levy` 读数会大幅下降。缓解：这是真实值而非名义值，六组对照已记录新旧差（trade_on 6,754→1,373）。
- 风险：`materialise` 给每人发钱改变了世界初始状态，物化哈希与六组哈希全换。缓解：人口曲线与物资读数逐位不变，只有 `state_hash` 与 `levy` 动。
- 回滚：`git revert` 本工单的实现提交即可回到 `12d8e29` 的世界；该世界没有开局钱包，货币层是空转的。