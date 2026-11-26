# JOB-0077 验收记录：市场开设规则与钱包（CAP-044 最后两条缺口）

- 判定：**completed**（能力 CAP-044 仍为 `部分`——第三条缺口「120 g 运力在新路网下重测」不在本 job）
- 落地提交：`a61a454`
- 规模：22 个文件，+1,335 / −38（`22 files changed, 1335 insertions(+), 38 deletions(-)`）
- 起始 HEAD：`f3bceeb`（在 worktree `.tmp/wt-c44` / 分支 `unit-c44` 上完成后以补丁形式并入主树）

## 1. 文件

| 文件 | 变更 | 说明 |
| --- | ---: | --- |
| `crates/world-sim/src/charter.rs` | 新建 10,667 B / 270 行 | 挂牌规则：`CHARTER_MIN_RESIDENTS = 4`、`CHARTER_MIN_FOOD_CAPACITY = Grams::new(64)`、`EVENT_KIND_MARKET_OPENED = "trade.market_opened"`、`MARKET_OPENED_PAYLOAD_LEN = 20`、`should_charter`（纯函数）、`encode_market_opened`/`decode_market_opened` |
| `crates/world-sim/tests/charter.rs` | 新建 13,332 B / 372 行 | 6 条集成测试 |
| `crates/world-sim/src/state.rs` | +37 | `Market::chartered_at: Option<Tick>`、`Economy::purses: BTreeMap<EntityId, Money>` |
| `crates/world-sim/src/change.rs` | +53 | `Mutation::OpenMarket { location }`（六张 match 表全补）、`Mutation::SetBeingPurse` 一类钱包写入 |
| `crates/world-sim/src/applier.rs` | +36 | 两个新变体的 validate/land 臂 |
| `crates/world-sim/src/systems/market_system.rs` | +128 | 挂牌判定 + 税金的一部分作为工资发进该地居民钱包 |
| `crates/world-sim/src/systems/consumption_system.rs` | +60 | 买粮从钱包付款（`consumption_system.rs:146` 的 `collapsible_if` 已改 let-chain） |
| `crates/world-sim/src/systems/needs_system.rs` | +2 | 与钱包相关的记账衔接 |
| `crates/world-sim/src/lib.rs` | +1 | `pub mod charter;` |
| `crates/world-sim/tests/registry_validation.rs` | +135 | 新变体进冲突集与注册表校验 |
| `crates/world-store/src/snapshot.rs` | +7 | `SUPPORTED_SCHEMA_VERSIONS` 8 |
| `crates/world-domain/src/version.rs` | +4 | `SchemaVersion::CURRENT` 8 |
| `crates/app-api/src/materialise.rs` | +2 | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重录 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | +8 | 重生成（44 向量 / 3,418 B） |
| `tests/population/baseline.json` | +20 | 六臂哈希重钉，**band 一条未动** |

## 2. 行为证据

### 2.1 挂牌判据是纯函数，且只看已提交状态

`should_charter(state, location)` 的三条否决按「便宜且确定」排列：地点不存在；已经有牌
（`Market::chartered_at` 是 `Some`）；承载或人口不到门槛。**不看 tick、不看随机数、不看遍历顺序**
——同一个已提交状态永远给出同一个答案。

两个门槛是同一件事的两种算法：`CHARTER_MIN_FOOD_CAPACITY = 64 g` 正是
`CHARTER_MIN_RESIDENTS = 4` × `GRAIN_CAPACITY_PER_RESIDENT = 16 g`。所以一块「养不起四口人」的地
即便暂时站着四口人也不挂牌——那样的集市只会是个过路驿站。

门槛故意定得低（一个小村落就够）：市场是「有人烟的地方就有交换」的制度，不是给大城特批的特权。

### 2.2 挂牌的幂等键是牌，不是账本

「有牌」读的是 `Market::chartered_at` 而**不是**「账本存不存在」。这条区别正是本 job 的核心：
账本仍然可以在挂牌之前就存在（粮仓先有粮），但「这是一个市场」从此只有一个来源。同一个地点
一生只开张一次，所以挂牌事件每个地点至多一条。

### 2.3 事件载荷可反解

`trade.market_opened` 是 20 字节定长小端（tick 8 + residents 4 + food_capacity 8）。离线读者能
反解出「这一刻这块地上有多少人、能养多少人」，否则「为什么这时候开张」就只剩一个地点 id。

### 2.4 钱是搬运，不是印钞

`crates/world-sim/src/state.rs` 里 `Economy::purses` 的 doc 写明：钱的来源与去向只有两条——
`market_system` 把税金的一部分当工资发给该地居民，`consumption_system` 让买粮的人从钱包付款。
两条都写成 `Mutation`，所以 `polity.treasury + Σ purses` 只会因抽税而增加。

钱包放在 `Economy` 而不是 `Being` 上，因为钱是经济侧的事实、`Being` 是生存记录；塞进 `Being` 会让
每一条生死/生育判定的构造点都要多填一个与判定无关的字段。存在的键不必是活人：死亡是
`Being::alive = false`，记录不删、钱包也不删，所以死人留下的钱在本切片既不流通也不继承。

## 3. 六臂基线：计数器逐字段未变，只有哈希移动

| 臂 | alive / births / deaths | locations | tick | state_hash（新，前 8 位） |
| --- | --- | ---: | ---: | --- |
| trade_off | 695 / 18 / 323 | 14 | 1000 | `ebdf110c` |
| trade_on | 863 / 71 / 208 | 14 | 1000 | `0f364281` |
| movement_on | 846 / 51 / 205 | 14 | 1000 | `73c5a748` |
| world_live | 888 / 9 / 121 | 14 | 1000 | `e141203f` |
| forage_only | 885 / 37 / 152 | 14 | 1000 | `226805ec` |
| nature_live | 982 / 3 / 21 | 14 | 1000 | `8fce630a` |

**唯一一处可见的语义变化**：`trade_off.grain_by_location` 多了 `ice_cap site 1: 0` 与
`ice_cap site 2: 0`。原因是挂牌机制第一次给「有居民、但零产量、因此从未有过收成和账本」的冰原
造出了**空市场**——这正是本 job 要得到的行为，不是产量变化（该臂冰原死亡数仍是 72 + 72）。

六个哈希全部移动，唯一原因是 `Market.chartered_at` 与 `Economy.purses` 进了 postcard 布局
（`SchemaVersion` 7→8）。**没有放宽任何 band 宽度。**

## 4. 金样

| 产物 | 数量 | 字节 | `--write` | `--check` |
| --- | ---: | ---: | ---: | ---: |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 44 向量 | 3,418 | 0 | 0 |
| `tests/world-golden/golden/world-golden.txt` | 234 向量（33 个世界） | 17,496 | 0 | 0 |

`kernel-vectors` 只有 4 行实质变化（两处 `schema_version` 7→8 及其 blake3 摘要）。`world-golden`
重新生成后与旧文件**逐字节相同**——它只对初始世界取哈希、不推进 tick，所以碰不到经济侧改动。
这条同时是一个**盲区提醒**：`world-golden --check` 绿对「世界跑起来之后行为变了」是盲的。

## 5. 门禁

合并后的主树（`.tmp\c44.patch` 已 `git apply --3way` 干净并入）上我亲手跑，全部 exit 0：

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | `exit=0` |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | `exit=0`（首跑 101 条，`consumption_system.rs:146` 的 `collapsible_if` 改 let-chain 后归零） |
| `cargo test --workspace --all-targets --no-fail-fast` | `exit=0`，197 个 `test result: ok` 行，0 失败 |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | `exit=0`，41 passed（宿主是独立 workspace，根 workspace 不会解析它） |
| `just verify` | `exit=0`；`boundary-check: OK modules=26 packages=23 dependency_edges=50 files_scanned=647 violations=0`、`kernel-vectors OK (3418 bytes, 44 vectors)`、`world-golden matches the generator (234 vectors, 33 archetype/seed worlds)`、contracts 27、studio 56 文件 / 779 测试、python 689 passed |
| `just test-replay` | `exit=0`（4 passed） |
| `just test-fault-injection` | `exit=0`，`result=PASS windows=3/3 repeats=1`，三个窗口 `window-1-mid-snapshot-write` / `window-2-orphan-window` / `window-3-post-commit` 全过 |
| `just test-population` | `exit=0`（baseline 8 / budget 3 / coverage 4 / stages 2） |
| `just test-e2e-rebuild` | `exit=0`（`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.63s freshness=ok`） |
| `just test-e2e` | `exit=0`（`ready_in=0.44s freshness=ok`，`command=list_worlds` 拿到回执） |

`just test-e2e` 首跑判 `stale` 是新鲜度门禁在做它该做的事（宿主二进制比源文件旧），`test-e2e-rebuild` 之后即通过。
`cargo test --manifest-path tests/population/Cargo.toml` 在 `baseline.json` 的 `job` 字段由描述性字符串改为 `JOB-0077` 之后又跑了一遍，仍全绿。

## 6. 偏差与记录在案的设计瑕疵

1. **第三条缺口没做。** 「120 g 运力在新路网下重测」不在本 job（它需要扫多个运力上限跑六臂，
   不是改数据模型）。CAP-044 因此仍是 `部分`。
2. **已在报告里记录、刻意没有重构的印钞路径**：市场按 `consumed_last × price` 无条件抽税，
   于是第一 tick 没人付钱，国库仍收到税并把其中一半当工资发进钱包——等于平白印钞，与
   `state.rs` 里「搬运而不是印钞」的注释矛盾。修它要动市场成交语义与人口曲线，属于另一单。
3. **刻意没有把吃饭门控在钱包上。** 让「没钱就饿死」进入人口曲线，会把基础生存绑在货币存量上，
   人口信号的解释力会被货币动态吃掉。所以买粮付钱是记账，不是生死判据。
4. **挂牌不门控成交。** 有账本就成交，所以测试 ④ 的诚实表述是「挂牌造出了原本不存在的市场，
   随后那市场真的记账成交」，不是「挂牌之后粮食开始流动」。
5. **`baseline.json` 的 `job` 字段写的是描述性字符串**，因为本轮没有开 job 目录。并入主树时
   改为 `JOB-0077`。
6. **`crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH`** 用真实入口
   `worldctl new --seed 1 --archetype realistic_earth` 重录为 `27205aa6…9ba2`（旧 `ff8ed0c6…`），
   不是从失败输出里抄的。
7. **`consumption_system.rs:146` 的 `collapsible_if`** 首跑 clippy 101，改 let-chain 后 0。

## 7. 未验证

1. 存量世界迁移：`SchemaVersion` 8 一律拒绝 7 及更早，本仓没有 migrator。
2. 货币继承、贷款、物价指数、跨区汇率：都没有，所以「钱多了以后世界会怎样」没有长期观测。
3. 挂牌阈值（4 口人 / 64 g）的标定：它比人口承载门槛低得多，但**没有做过「阈值改成 8 或 128
   会怎样」的对照**，只验证了「零产量冰原也能开市场」这一个方向。
4. 六臂之外的世界规模（2,000 / 5,000 being）：只跑了 seed 1 / 1,000 being / 1,000 tick。
5. 钱包在长跑里的货币总量漂移：`purses` 只在 1,000 tick 的六臂里观测过，没有 10,000 tick 的
   总量曲线——而第 6 条偏差说那里有一条已知的印钞路径。

## 8. 与前序 job 的关系

- JOB-0064（G1 真路网）给了 `hops_between` 一个有意义的度量，本 job 补的是**制度**那一半：
  谁够格成为市场。两件事正交，所以 `trade_off` 臂的计数器一动不动。
- JOB-0066（聚居修正）与 JOB-0071（两个免费午餐定价）都在动人口曲线，本 job 刻意**不**动：
  六臂计数器逐字段未变是这条自制约束的证据。
- JOB-0073（durable 归档）与本 job 都动了 `SchemaVersion`，但那是两个不同的版本位（6→7 与 7→8），
  互不覆盖。

## 9. 结论

CAP-044 的两条结构性缺口关掉了：没有市场的地点现在会被制度性地挂牌，钱有了第二个持有者且流向
可对账。**能力保持 `部分`**，因为第三条缺口（运力重测）没做，而且本 job 自己发现了一条新的
货币缺陷（无条件抽税导致首 tick 印钞）——记录下来而不是悄悄绕开，是这一族 job 的一贯做法。