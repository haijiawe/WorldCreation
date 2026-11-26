# JOB-0112 验证：国库的钱要花出去

## 1. 交付身份

- 工单：JOB-0112（经济层收口第三步，接 JOB-0108「钱的闭环」与 JOB-0111「代际转账」）。
- 实现提交：`4703ad745c497c999ec31c37c70d3732f968afc9`。
- 回滚点：`e2f90839513b2b284c2e6542942a02611d269a1e`（JOB-0111 的绑定提交）。
- 契约：[contract.md](contract.md)。

## 2. 交付物

| 文件 | 变化 | 作用 |
| --- | --- | --- |
| `crates/world-sim/src/systems/relief_system.rs` | 新建 | 赈济系统本体 + 6 条单测 |
| `crates/world-sim/src/systems/mod.rs` | `ALL_META` 46→47、注册表测试 46→47、文档「四十六」→「四十七」 | 把系统装进出货批次 |
| `crates/world-sim/tests/registry_validation.rs` | 冲突集 735→767、`registry.len()` 46→47 | 平行冲突表重钉 |
| `tools/dev/worldctl/src/census.rs` | `core.len()` 26→27、`+30`→`+31`、清单加 50 | census 口径 |
| `tests/population/tests/coverage.rs` | `CORE` 24→25（加 50） | 覆盖门禁 |
| `tests/population/baseline.json` | 六组 `state_hash` 全换、`job` 改 JOB-0112、reason 追加两段 | 六组对照重钉 |
| `docs/03`、`docs/06`、`docs/11`、`docs/12`、`README.md` | 文档 | 说明与缺口 |

## 3. 标定与判据

| 常量 | 值 | 为什么是这个数 |
| --- | --- | --- |
| `SYSTEM_ID` | `SystemId::new(50)` | 现有系统最大是 49（`logistics_system`）。 |
| `RUN_EVERY_TICKS` | 24 | 一天一次。救济是按天的事，逐 tick 发等于把一天的钱分二十四次发。 |
| `Stage` | `ResolveDomains` | 与其它经济系统同阶段。 |
| `RELIEF_HUNGER_BP` | 6,000 | 饿度到六成才算「真饿」。低于它的不发，免得把钱发给不饿的人。 |
| `RELIEF_PURSE_FLOOR` | 30 文 | 一公斤谷物基准价 6 文，30 文够吃五公斤；到这个数就不算「没钱」。 |
| `RELIEF_GRANT` | 20 文 | 一次发三公斤多一点的饭钱。数额是标定，不是现实数据。 |
| `RELIEF_BUDGET_BP` | 2,000 | 一天最多花国库的两成，留下周转。 |

**判据**：预算 `= treasury × 2,000 / 10,000`（向下取整），预算 `<= 0` 直接返回；按 `society.beings` 的 `BTreeMap` 升序遍历，跳过死人、饿度不足、钱包已达 30 文的人；每人 `grant = min(20, 剩余预算)`；末尾只在真发过钱时写一条 `AddPolityTreasury { delta: -已发 }`。

## 4. 写出的变异

| 变异 | 用途 | 校验要点 |
| --- | --- | --- |
| `SetBeingPurse { id, value }` | 每人一笔，写绝对值 | `require_being`；不要求活着 |
| `AddPolityTreasury { delta }` | 一 tick 一笔，负数支出 | `require_treasury_delta` |

一个人一 tick 最多一条钱包写入，国库一 tick 最多一条，所以不会撞 `DuplicateWrite`。

## 5. 单测

`cargo test -p world-sim --lib relief` → **6 passed**。

| 测试 | 断言 |
| --- | --- |
| `a_hungry_person_without_money_is_paid_from_the_treasury` | 国库 1,000、饿度 7,000、钱包 0 → 钱包 20、国库 980 |
| `a_person_who_can_afford_a_meal_is_left_alone` | 钱包 30 → 一条变异都不发 |
| `a_person_who_is_not_hungry_is_left_alone` | 饿度 1,000、钱包 0 → 不发 |
| `an_empty_treasury_pays_nothing` | 国库 0 → 不发 |
| `the_budget_stops_at_a_share_of_the_treasury` | 国库 100、两个人饿穷 → 只发第一个（id 小） |
| `the_dead_are_not_paid` | 死人饿度 9,000、钱包 0 → 不发 |

测试脚手架直接构造 `SystemContext`（`state`/`tick`/`rng`/`events`）并读回 `ChangeSet`，不经注册表。

## 6. 金样与计数点

| 项 | 变化 | 证据 |
| --- | --- | --- |
| 冲突集 | 735 → **767**（+32） | `cargo test -p world-sim --test registry_validation` 10 passed |
| 注册表系统数 | 46 → **47** | 同上 |
| census 核心系统 | 26 → **27** | `cargo test -p worldctl --lib` 34 passed |
| coverage `CORE` | 24 → **25** | `cargo test --test coverage` 4 passed |
| `kernel-vectors` | **零 diff**（4,086 B / 50 向量） | `cargo run -q -p kernel-vectors -- --check` OK |
| `world-golden` | **零 diff**（234 向量 / 33 世界） | `cargo run -q -p world-golden -- --check` ok |
| `SchemaVersion` | 仍 **17** | 没有新状态表 |
| 物化哈希 | **不变** | `cargo test -p app-api` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` |

冲突集多出 32 条，因为赈济系统在 `ResolveDomains` 阶段写 `Economy` 与 `Polity` 两个镜头，与同阶段读写这两个镜头的系统两两成对。

## 7. 六组对照

`cargo test --manifest-path tests/population/Cargo.toml --test baseline` → **8 passed / 40.69 s**。

| 组 | 存活 | 出生 | 死亡 | 抽成 | `state_hash` |
| --- | --- | --- | --- | --- | --- |
| trade_off | 691 | 20 | 329 | 0 | `e99e60ea…` |
| trade_on | 929 | 65 | 136 | 1,480 | `454dd568…` |
| movement_on | 932 | 65 | 133 | 1,410 | `718cf431…` |
| world_live | 980 | 12 | 32 | 167 | `ef3cb82c…` |
| forage_only | 976 | 36 | 60 | 328 | `a02d05b5…` |
| nature_live | 913 | 65 | 152 | 1,354 | `712ab709…` |

**读数一位没动，`state_hash` 六条全换。** 六条哈希变是必然的：注册表多了一个系统，它每个 tick 都写自己的 `SetLastRun`。

救济为什么没改变读数，见 §9 的推断与 §10 的未验证。

## 8. 四条门禁

四条门禁在同树合跑（本单的改动 + 子代理 JOB-0113 的内容包文档编辑改动，两单一起跑，因为工作区只有一份）：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**，189 段 / **3,631 passed** / 0 failed / 9 ignored；contracts 29、studio 83 文件 / 1,234、python 689 in 22.40s、ui-class 909 css / 788 jsx、`kernel-vectors` 4,086 B / 50 向量零 diff、`world-golden` 234 向量 / 33 世界零 diff |
| `just test-population` | **exit 0**，9 段 / 21 passed，各段耗时合计 93.95 s（baseline 42.72、budget 36.71、migration 10.82、coverage 0.95、money 1.39、movement 1.36） |
| `just test-replay` | **exit 0**，2 段 / 20 passed（`session_persistence` 16 + `worldctl` golden 4） |
| `just test-e2e-rebuild` | **exit 0**，`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.68s startup_correlation=… freshness=ok exit=0` |

`just verify` 的 passed 比 JOB-0111 的 3,616 多 15 条 = 本单的 6 条赈济单测 + 子代理那单的 9 条文档读写单测。

## 9. 推断

1. **救济在六组里大概率一次都没发出去。** 触发条件要求「饿度 ≥ 6,000 且钱包 < 30 文」，而六组世界每人开局一千文，工资与货款又在人与人之间流动，饿到六成的人手里通常还有钱。这是推断：我们只观测到读数逐位不变，没有逐 tick 统计过发放次数。
2. **救济不会破坏货币守恒。** 它只做转账，钱从国库进钱包，一分不新印；`tests/population/tests/money.rs` 的「600 tick 内总量增长正好为 0」在救济上线后通过，这是实测。
3. **救济的真实效果要等「大量赤贫者」出现才看得见。** 现在世界里没有人会穷到 30 文以下——开局一千文、饿死之前钱还在。这条能力是为将来（失业、价格暴涨、灾年）准备的。

## 10. 未验证

1. **没测过救济在真实一千 tick 世界里到底发过几次。** census 的 `Report` 不暴露国库与钱包，我们只能在单测里证明它按规则工作，不能在六组里给出「发放次数 = 0」的直接证据。
2. **没测过国库长期被抽干后的后果。** 维护与工程现在还不花国库的钱，所以「救济把国库花空」的连锁反应无法观测。
3. **没测过一天内多人同时符合条件、预算刚好卡在中间的边界。** 单测只覆盖了「预算够两个人中的一个」。
4. **阈值 6,000 与 30 文没有做过敏感性分析。** 调高或调低会让六组读数变多少，没有测。
5. **没测过与新生儿赤贫同时发生的情况。** JOB-0111 之后新生儿钱包可能为 0（长辈也没钱时），那种世界才真正需要赈济，但六组不是那种世界。

## 11. 偏差

1. **只发钱，不发粮。** 政府采购实物、发粮票、价格补贴这三条更复杂的出口都没做。
2. **不看这个人为什么没钱。** 懒汉、赌徒、刚被罚款的人一视同仁，只要有饿又穷就发。
3. **不看地方财政。** 国库是全世界一个，没有地方税与地方救济。
4. **一天一次，没有紧急通道。** 饿死发生在一天之内也等不到救济。
5. **发放顺序是 `EntityId` 升序，不是「最饿优先」。** 预算不够时先发的不是最需要的人。

## 12. 风险

1. 救济让「饿死」变得可以通过国库购买，长期等于给人口设了一个下限；这会让六组未来的读数比现在更稳，可能掩盖真实的经济失败。
2. 国库的两成是硬上限，但国库的钱来自抽税，抽税来自贸易——贸易崩了救济跟着断。
3. 阈值可能让「刚好 31 文的人」在饿死边缘拿不到一分钱，边界不公平。
4. 六组读数逐位不变容易被误读成「这个系统没生效」。§9 的推断必须一起读。

## 13. 复核入口

- 规则：`crates/world-sim/src/systems/relief_system.rs`。
- 装配：`crates/world-sim/src/systems/mod.rs` 的 `ALL_META` 与 `default_registry_where`。
- 口径：`tools/dev/worldctl/src/census.rs`、`tests/population/tests/coverage.rs`。
- 重跑：`cargo test -p world-sim --lib relief`、`cargo test --manifest-path tests/population/Cargo.toml --test baseline`。

## 14. 绑定

- 实现提交：`4703ad745c497c999ec31c37c70d3732f968afc9`（「JOB-0112：国库也会花钱了」）。
- 绑定提交：本文件所在提交（「JOB-0112：把验收记录绑定到 4703ad7」）。
- 回滚：`git revert 4703ad74` 会同时退回冲突集 767 → 735、注册表 47 → 46、census 27 → 26、coverage 25 → 24；回滚点是 JOB-0111 的绑定提交 `e2f90839513b2b284c2e6542942a02611d269a1e`。
- 一句话结论：国库终于会花钱，但只发给又饿又穷的人，且一分钱不新印——六组对照的存活、出生、死亡、运量、抽成一位没动，货币总量仍然守恒。
