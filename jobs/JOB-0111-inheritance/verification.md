# JOB-0111 验收：钱在代际之间转

## 1. 交付身份

- 工单：JOB-0111（经济层收口，排在 JOB-0108 之后）。
- 实现提交：本文件随实现同提交，哈希写在第 8 节。
- 回滚点：JOB-0110 的绑定提交 `752885afb79626980511e4dfd2b80e11396de1d0`。
- 起因：用户 m13517「新生儿哪来的钱，都是长辈给的，符合逻辑点好不好」。把「出生就发钱」列成缺口本身就是设计错误，这一单改成转账。

## 2. 交付物

| 编号 | 交付物 | 位置 |
| --- | --- | --- |
| 1 | `inheritance` 模块（赠予与分产两条纯函数） | `crates/world-sim/src/inheritance.rs`（新建） |
| 2 | 模块注册 | `crates/world-sim/src/lib.rs` |
| 3 | 出生出资 | `crates/world-sim/src/systems/population_system.rs` |
| 4 | 遗产结算（含饿死补结） | `crates/world-sim/src/systems/aging_system.rs` |
| 5 | 放行「同一 change set 里的新生儿钱包」 | `crates/world-sim/src/applier.rs` |
| 6 | 冲突集重钉 733 → 735 | `crates/world-sim/tests/registry_validation.rs` |
| 7 | 六组 baseline 重钉 | `tests/population/baseline.json` |
| 8 | 11 条新单测 | 见第 4 节 |
| 9 | 契约与验收 | `jobs/JOB-0111-inheritance/` |
| 10 | 文档 | `docs/03`、`docs/06`、`docs/11`、`docs/12`、`README.md` |

## 2.1 标定与常量

| 名字 | 值 | 位置 | 说明 |
| --- | --- | --- | --- |
| `NEWBORN_SHARE_BP` | 1,000（十分之一） | `inheritance.rs` | 长辈出自己钱包的这个比例 |
| `NEWBORN_PURSE_CAP` | 200 文 | `inheritance.rs` | 单个孩子最多拿走这么多 |
| 出资人判据 | `aging::is_fertile` | `population_system.rs` | 同地点、活着、16–50 岁 |
| 轮流出资 | `parents[slot % parents.len()]` | `population_system.rs` | 同一 tick 生多个孩子时轮流 |
| 长辈列表顺序 | `EntityId` 升序 | `population_system.rs` | 确定性 |
| 继承人判据 | 同地点 `alive && !deaths.contains` | `aging_system.rs` | 同一 tick 死的人不继承 |
| 分产 | 均分，余数给 `EntityId` 最小者 | `inheritance.rs` | `heir_shares` |
| 无人继承 | 整笔进国库 | `aging_system.rs` | `AddPolityTreasury` |
| 补结时滞 | 最多 1 天（24 tick） | `aging_system.rs` | 饿死由 `needs_system` 判定 |

## 3. 出生与继承的行为

### 3.1 出生

`population_system` 在每个有出生名额的地点：收集同地点育龄活人（`BTreeMap` 升序遍历，因此顺序固定）→ 逐个出生 → 第 `slot` 个孩子由 `parents[slot % parents.len()]` 出资 → 出资额 `inheritance::newborn_gift(长辈剩余钱包)` → 记进 `gifts` → 循环结束后每个长辈写一条 `SetBeingPurse`（`钱包 - 累计出资`）。

没有育龄长辈时不报错、不改任何钱包（孩子 0 文）。长辈越穷孩子越少：5 文钱包出 0 文。

### 3.2 继承

`aging_system` 第一趟照旧登记与变老，寿终的人 `SetBeingAlive{false}` 并进 `deaths`。第二趟：

1. 收集要结的人 = 「今天寿终的」∪「`alive == false` 且钱包 > 0 的」（后者是饿死的人，`needs_system` 不会替他们结账）；
2. 每个人先写 `SetBeingPurse{0}` 清零；
3. 继承人 = 同地点、`alive == true`、不在本 tick 死亡名单；
4. `heir_shares(钱包, 人数)` 均分，余数给 `EntityId` 最小者；累进 `credits`（同一人可能继承多笔）；
5. 一个继承人也没有 → 整笔累进 `treasury_gain`，末尾一条 `AddPolityTreasury`；
6. 末尾统一写 `credits` 里的每个人一次。

### 3.3 为什么不会重复写钱包

`population_system` 与 `aging_system` 各自一个 `ChangeSet`，`tick.rs` 逐个系统 `apply` 到同一份 `working` 状态；一个系统内部对同一人的多次出资/继承先在 `BTreeMap` 累加，只在末尾写一次。所以「同一主体同一字段一 tick 只能写一条」的规矩没有被破坏。

## 4. 单测

| 模块 | 条数 | 名字与断言 |
| --- | --- | --- |
| `inheritance` | 4 | `a_child_gets_a_tenth_of_the_purse_up_to_the_cap`（1,000→100、500→50、10,000→200）；`a_purse_too_thin_gives_nothing_rather_than_a_debt`（0/5/−40 都是 0）；`an_estate_is_split_evenly_and_the_remainder_goes_first`（100/3 → [34,33,33]）；`an_estate_without_heirs_is_empty_and_nothing_is_invented`（0 人 → 空） |
| `aging_system` | 26（+4） | 新增：`the_dead_hand_their_purse_to_the_living_and_it_is_not_burned`（300 → 死者 0、两人各 150）；`an_estate_without_heirs_goes_to_the_treasury`（250 → 国库）；`a_corpse_inherits_nothing_even_if_it_dies_the_same_day`（同日死两人 → 唯一活人 200）；`a_starved_body_still_settles_its_purse_on_the_next_day`（已死 + 90 文 → 次日给活人）；`the_meta_names_the_three_layers_a_death_touches`（Society/Economy/Polity） |
| `population_system` | +3 | `a_newborn_is_given_a_tenth_of_a_elders_purse_and_nothing_is_minted`（两长辈各 1,000、生两个 → 孩子各 100、长辈各 900）；`a_purse_too_thin_gives_the_newborn_nothing`（长辈各 5 文 → 0 条钱包写入）；`elders_without_a_purse_do_not_owe_the_newborn_anything`（无钱包 → 不欠） |

实测：`cargo test -p world-sim --lib` **784 passed**；`cargo test -p world-sim --lib aging` 26 passed；`cargo test -p world-sim --lib inheritance` 4 passed。

## 5. 金样与计数点

| 项 | 结果 | 原因 |
| --- | --- | --- |
| 冲突集 | 733 → **735** | `aging_system` 的 META 多了 `Economy` 读、`Economy`+`Polity` 写，与同阶段系统多成两对 |
| `SchemaVersion` | 17（不变） | 没有新字段进快照语义（`purses` 早就在） |
| 系统数 | 46（不变） | 不新增系统 |
| `Mutation` 变体 | 不变（`SetBeingPurse` 仍 25） | 只放宽了校验 |
| kernel-vectors | 4,086 B / 50 向量，零 diff | 内核 wire 没动 |
| world-golden | 234 向量 / 33 世界，零 diff | 生成器没动 |
| 物化哈希 | `a41e05b698…`（不变） | 造世界时仍是每人一笔开局钱包 |

## 6. 六组对照

只重钉了抽成与 `state_hash`，其余逐位不变：

| 对照 | 存活/出生/死亡 | 抽成（旧→新） | `state_hash` 前 8 位 |
| --- | --- | --- | --- |
| trade_off | 691/20/329（不变） | 0 → 0 | 88cdff97 |
| trade_on | 929/65/136（不变） | 1,373 → **1,480** | 见 baseline.json |
| movement_on | 932/65/133（不变） | 1,367 → **1,410** | 见 baseline.json |
| world_live | 980/12/32（不变） | 83 → **167** | 见 baseline.json |
| forage_only | 976/36/60（不变） | 206 → **328** | 见 baseline.json |
| nature_live | 913/65/152（不变） | 1,271 → **1,354** | 见 baseline.json |

运量（`shipped`/`delivered`/`burned`）也逐位不变，说明变的只有「钱在谁手里」，不是「货运了多少」。

## 7. 门禁

四条仓库门禁全部 exit 0：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0；**189 段 / 3,616 passed / 0 failed / 9 ignored**（0109+0110 是 3,605，+11 = inheritance 4 + aging 4 + population 3）；contracts 27；studio 83 文件 / 1,224 条；python 689 passed in 23.87s；ui-class 904 css / 783 jsx（0 orphans / 0 dead blocks）；kernel-vectors 4,086 B / 50 向量零 diff；world-golden 234 向量 / 33 世界零 diff |
| `just test-population` | exit 0；**9 段 / 21 passed**（baseline 33.96 s、budget 12.20 s、coverage 0.89 s、migration 1.91 s、money 1.81 s 等） |
| `just test-replay` | exit 0；**16 + 4**（`session_persistence` 16、`worldctl` golden 4） |
| `just test-e2e-rebuild` | exit 0；`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.67s`（freshness ok、命令往返一次、干净退出） |

两次编译期失败都不是代码问题，记在这里以免下次重踩：

1. `just verify` 第一次倒在 clippy `manual_clamp`（`inheritance.rs` 的 `share.min(CAP).max(0)`），改成 `share.clamp(0, NEWBORN_PURSE_CAP)`。
2. 之后连跑三次都倒在编译期，报 `页面文件太小，无法完成操作（os error 1455）` 与 `only metadata stub found for rlib dependency core/std`——机器提交内存被占满，rustc 根本跑不完，不是代码错误。改成限制并行（`CARGO_BUILD_JOBS=4`、后续用 3）重跑即通过；`just test-population` 同理。**这台机器同时开多个 cargo 时容易撞上这个，遇到「页面文件太小」不要怀疑代码。**

## 8. 绑定

- 实现提交：`e44722f9a700920a5e190f3b9f272591e8a8e55d`（「JOB-0111：钱开始在两代人之间转」，13 个文件）。
- 绑定提交：本文件所在提交（「JOB-0111：把验收记录绑定到 e44722f」）。
- 回滚：`git revert e44722f9` 会同时退回冲突表 735 → 733 与六组抽成读数；回滚点是 JOB-0110 的绑定提交 `752885afb79626980511e4dfd2b80e11396de1d0`。
- 一句话结论：孩子出生时的钱是长辈给的、人死了的钱归活人，两处都是转账；货币总量仍然守恒，六组对照的存活与运量一位没动。
