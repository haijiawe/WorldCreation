# JOB-0077 契约：市场开设规则与钱包（CAP-044 的前两条缺口）

- 状态：completed
- 能力：CAP-044（跨区贸易与人口曲线）——状态仍 `部分`，本 job 关掉其中两条缺口
- 起始 HEAD：`f3bceeb`（在独立 worktree `.tmp/wt-c44` / 分支 `unit-c44` 上完成）
- 归属：`world-domain`（版本号）+ `world-sim`（规则与系统）+ `world-store`（快照支持）+ `app-api`（初始世界哈希重录）+ `tests/population`（基线）

## 这个 job 要解决什么

`docs/06` 的 CAP-044 剩三条缺口：

1. **没有市场的地点永远到不了。** 在此之前，「有没有市场」不是被谁决定的事实：某个地点第一次
   收到任何流量（收成、运进的粮、加工投入）时，`applier` 在落 `Mutation::SetGoodStock` 的过程中
   顺手 `or_insert_with` 出一个 `Market`。于是市场的存在是投递的副作用——有粮的地方自动有市场，
   没粮的地方永远没有，也没有任何一条记录说明「这里为什么有市场」。
2. **没有钱包。** 货币只有国库一个持有者，居民手里没有钱，买卖只能是「国库对居民」。
3. **120 g 运力未在新路网下重测**（本轮仍未做，见「不属于本 job 的事」）。

## 必须遵守的不变量

1. **挂牌判据必须是纯函数，且只看已提交状态。** 不看 tick、不看随机数、不看遍历顺序。同一个
   已提交状态永远给出同一个答案。
2. **「有市场」只能有一个来源。** 挂牌由 [`charter::should_charter`] 判定、经 `Mutation::OpenMarket`
   落库。账本可以在挂牌之前就存在（粮仓先有粮），但「这是一个市场」从此只由规则决定。
3. **挂牌是幂等的。** 幂等键是 `Market::chartered_at`，不是「账本存不存在」——一个地点一生只
   开张一次，所以挂牌事件每个地点至多一条。
4. **事件载荷必须定长且可解码。** `trade.market_opened` 是 20 字节（tick 8 + residents 4 +
   food_capacity 8），离线读者要能反解出「这一刻这块地上有多少人、能养多少人」，否则「为什么
   这时候开张」就只剩一个地点 id。
5. **钱的流向必须能对账。** `polity.treasury + Σ purses` 只允许因抽税而增加；工资与货款都是
   搬运，不是印钞。任何一条路径违反这句话就是缺陷，不是特性。
6. **不许把吃饭门控在钱包上。** 让「没钱就饿死」进入人口曲线会把基础生存绑在货币存量上，
   人口信号的解释力会被货币动态吃掉。
7. **重钉人口基线时不许放宽 band。** 计数器变了要查清原因；只有哈希变了要说明是哪段布局造成的。
8. **不许删测试、不许放宽既有断言。**

## 不属于本 job 的事

- 第三条缺口「120 g 运力在新路网下重测」：另开一单。它的做法是扫多个运力上限跑六臂，不是改
  数据模型。
- **已在报告里记录、但刻意没有重构的设计瑕疵**：市场按 `consumed_last × price` 无条件抽税，
  于是第一 tick 没人付钱，国库仍收到税并把其中一半当工资发进钱包——等于平白印钞，与
  `state.rs` 里「搬运而不是印钞」的注释矛盾。修它要动市场成交语义与人口曲线，属于另一单。
- 货币的继承、贷款、物价指数、跨区汇率：都没有。
- 已有市场的存量世界迁移（`SchemaVersion` 8 一律拒绝 7 及更早，本仓没有 migrator）。

## 验收命令

```
cargo fmt --all -- --check
cargo clippy -p world-sim -p world-store -p world-domain --all-targets --all-features -- -D warnings
cargo test -p world-sim --all-targets --no-fail-fast
cargo test --manifest-path tests/population/Cargo.toml
cargo test -p world-store
cargo test -p app-api --all-targets
cargo run -p kernel-vectors -- --check
cargo run -p world-golden -- --check
```

## 回滚点

`f3bceeb`。回滚会同时抹掉 `Mutation::OpenMarket`、`Market::chartered_at`、`Economy.purses` 与
`SchemaVersion` 8；因为它动了 `WorldState` 布局，回滚同时要求把两条金样与六臂基线一起退回。
